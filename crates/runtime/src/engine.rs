use crate::{
    Error, RecordFeed, Registry, Result, Sink, Source, SourceContext,
    components::{LocalSourceContext, Processor},
    config::{Pipeline, read_pipeline, resolved_path},
    model::{digest, digest_json},
    state::{Limits, SinkStatus, SourceStatus, State},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Mutex as AsyncMutex, watch},
    task::{JoinHandle, JoinSet},
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Stopped,
    Starting,
    Running,
    Degraded,
    Stopping,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    Already,
    Accepted,
}

#[derive(Serialize)]
pub struct Status {
    pub pipeline_id: String,
    pub phase: Phase,
    pub sources: BTreeMap<String, SourceStatus>,
    pub sinks: BTreeMap<String, SinkStatus>,
}

#[derive(Clone)]
pub struct LoadedPipeline {
    pipeline: Pipeline,
    base: PathBuf,
    registry: Registry,
}

struct Prepared {
    sources: BTreeMap<String, SourceWorker>,
    sinks: BTreeMap<String, Box<dyn Sink>>,
    processors: Arc<[Arc<dyn Processor>]>,
}

struct SourceWorker {
    plugin: String,
    source: Box<dyn Source>,
}

impl Prepared {
    fn binding_fingerprint(&self) -> String {
        let path_key = |path: &Path| digest(path.as_os_str().as_bytes());
        let inputs: Vec<_> = self
            .sources
            .iter()
            .map(|(name, worker)| {
                let paths: Vec<_> = worker
                    .source
                    .input_paths()
                    .into_iter()
                    .map(path_key)
                    .collect();
                (name, paths, worker.source.binding_key())
            })
            .collect();
        let outputs: Vec<_> = self
            .sinks
            .iter()
            .map(|(name, sink)| (name, sink.output_path().map(path_key), sink.binding_key()))
            .collect();
        digest_json(&(inputs, outputs))
    }
}

fn file_identity(path: &Path) -> Option<(u64, u64)> {
    path.metadata()
        .ok()
        .map(|metadata| (metadata.dev(), metadata.ino()))
}

impl LoadedPipeline {
    pub fn load(path: impl AsRef<Path>, registry: Registry) -> Result<Self> {
        let (pipeline, base) = read_pipeline(path.as_ref())?;
        let loaded = Self {
            pipeline,
            base,
            registry,
        };
        loaded.prepare()?;
        Ok(loaded)
    }

    fn configure_state(&self, state: &State, prepared: &Prepared) -> Result<()> {
        let fingerprint = match self.base.to_str() {
            Some(base) => digest_json(&(base, &self.pipeline)),
            None => digest_json(&(self.base.as_os_str().as_bytes(), &self.pipeline)),
        };
        state.configure(&fingerprint, &prepared.binding_fingerprint())
    }

    fn prepare(&self) -> Result<Prepared> {
        let mut sources = BTreeMap::new();
        let mut sinks = BTreeMap::new();
        let mut paths = BTreeSet::new();
        let mut physical_files = BTreeSet::new();
        for (name, spec) in &self.pipeline.sources {
            let source = self
                .registry
                .source(name.clone(), spec.clone(), &self.base)?;
            for path in source.input_paths() {
                paths.insert(path.to_path_buf());
                physical_files.extend(file_identity(path));
            }
            let plugin = source.component_type().unwrap_or(&spec.kind).to_owned();
            sources.insert(name.clone(), SourceWorker { plugin, source });
        }
        for (name, spec) in &self.pipeline.sinks {
            let sink = self.registry.sink(name.clone(), spec.clone(), &self.base)?;
            if let Some(path) = sink.output_path()
                && (!paths.insert(path.to_path_buf())
                    || path.is_dir()
                    || file_identity(path).is_some_and(|identity| !physical_files.insert(identity)))
            {
                return Err(Error::config(format!(
                    "Conflicting output path for Sink {name}"
                )));
            }
            sinks.insert(name.clone(), sink);
        }
        let processors = self
            .pipeline
            .processors
            .iter()
            .cloned()
            .map(|spec| self.registry.processor(spec, &self.base))
            .collect::<Result<Vec<_>>>()?;
        Ok(Prepared {
            sources,
            sinks,
            processors: processors.into(),
        })
    }
}

struct Job {
    cancel: CancellationToken,
    handle: JoinHandle<()>,
}

pub struct Runtime {
    loaded: LoadedPipeline,
    state_dir: PathBuf,
    state: Arc<State>,
    phase: watch::Sender<Phase>,
    failure: Arc<Mutex<Option<Error>>>,
    job: AsyncMutex<Option<Job>>,
}

impl Runtime {
    pub fn open(loaded: LoadedPipeline, state_dir: impl AsRef<Path>) -> Result<Self> {
        let working_dir = std::env::current_dir().map_err(Error::state)?;
        let state_dir = resolved_path(&working_dir.join(state_dir))?;
        let prepared = loaded.prepare()?;
        check_state_paths(&prepared, &state_dir)?;
        let state = Arc::new(State::open(&state_dir, Limits::default())?);
        loaded.configure_state(&state, &prepared)?;
        Ok(Self {
            loaded,
            state_dir,
            state,
            phase: watch::channel(Phase::Stopped).0,
            failure: Arc::new(Mutex::new(None)),
            job: AsyncMutex::new(None),
        })
    }

    pub fn status(&self) -> Result<Status> {
        let sources: BTreeMap<_, _> = self
            .loaded
            .pipeline
            .sources
            .keys()
            .map(|name| Ok((name.clone(), self.state.source_status(name)?)))
            .collect::<Result<_>>()?;
        let sinks: BTreeMap<_, _> = self
            .loaded
            .pipeline
            .sinks
            .keys()
            .map(|name| Ok((name.clone(), self.state.sink_status(name)?)))
            .collect::<Result<_>>()?;
        let mut phase = *self.phase.borrow();
        if phase == Phase::Running
            && (sources.values().any(|s| s.error_code.is_some())
                || sinks.values().any(|s| s.error_code.is_some()))
        {
            phase = Phase::Degraded;
        }
        Ok(Status {
            pipeline_id: self.loaded.pipeline.id.clone(),
            phase,
            sources,
            sinks,
        })
    }

    /// Expose committed records from a named SQLite Sink in this Pipeline.
    pub fn record_feed(&self, sink: &str) -> Result<RecordFeed> {
        if !self
            .loaded
            .pipeline
            .sinks
            .get(sink)
            .is_some_and(|spec| spec.kind == "sqlite")
        {
            return Err(Error::config(
                "Record feed requires a configured SQLite Sink",
            ));
        }
        let prepared = self.loaded.prepare()?;
        check_state_paths(&prepared, &self.state_dir)?;
        let path = prepared.sinks[sink]
            .output_path()
            .ok_or_else(|| Error::config("Record feed requires a SQLite output path"))?;
        RecordFeed::open(path, &self.loaded.pipeline.id)
    }

    pub async fn start(&self, once: bool) -> Result<Transition> {
        let mut slot = self.job.lock().await;
        match *self.phase.borrow() {
            Phase::Starting => return Ok(Transition::Accepted),
            Phase::Running | Phase::Degraded => return Ok(Transition::Already),
            Phase::Stopping => return Err(conflict()),
            Phase::Stopped | Phase::Failed => {}
        }
        let prepared = self.loaded.prepare()?;
        check_state_paths(&prepared, &self.state_dir)?;
        if once && prepared.sources.values().any(|s| !s.source.finite()) {
            return Err(Error::config("run --once requires finite Sources"));
        }
        self.loaded.configure_state(&self.state, &prepared)?;
        for name in prepared.sources.keys() {
            self.state.source_error(name, None)?;
        }
        *self.failure.lock().map_err(Error::state)? = None;
        let cancel = CancellationToken::new();
        let phase = self.phase.clone();
        let worker_cancel = cancel.clone();
        let state = self.state.clone();
        let failure = self.failure.clone();
        let pipeline_id = self.loaded.pipeline.id.clone();
        self.phase.send_replace(Phase::Starting);
        let handle = tokio::spawn(async move {
            phase.send_if_modified(|current| {
                if *current != Phase::Starting {
                    return false;
                }
                *current = Phase::Running;
                true
            });
            let outcome = run_pipeline(prepared, state, pipeline_id, once, worker_cancel).await;
            match outcome {
                Ok(()) => {
                    phase.send_replace(Phase::Stopped);
                }
                Err(error) => {
                    *failure.lock().expect("runtime failure lock") = Some(error);
                    phase.send_replace(Phase::Failed);
                }
            }
        });
        *slot = Some(Job { cancel, handle });
        Ok(Transition::Accepted)
    }

    pub async fn stop(&self) -> Result<Transition> {
        self.request_stop(false).await
    }

    async fn request_stop(&self, force: bool) -> Result<Transition> {
        let slot = self.job.lock().await;
        let phase = *self.phase.borrow();
        match phase {
            Phase::Stopped | Phase::Failed => Ok(Transition::Already),
            Phase::Starting if !force => Err(conflict()),
            Phase::Stopping => Ok(Transition::Accepted),
            _ => {
                if let Some(job) = &*slot {
                    self.phase.send_if_modified(|current| {
                        if matches!(current, Phase::Stopped | Phase::Failed) {
                            return false;
                        }
                        *current = Phase::Stopping;
                        true
                    });
                    job.cancel.cancel();
                }
                Ok(Transition::Accepted)
            }
        }
    }

    pub async fn shutdown(&self) -> Result<()> {
        self.request_stop(true).await?;
        self.wait().await
    }

    pub async fn wait(&self) -> Result<()> {
        let mut phase = self.phase.subscribe();
        let _ = phase
            .wait_for(|phase| matches!(phase, Phase::Stopped | Phase::Failed))
            .await
            .map_err(Error::state)?;
        self.failure
            .lock()
            .map_err(Error::state)?
            .clone()
            .map_or(Ok(()), Err)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(job) = self.job.get_mut().take() {
            job.cancel.cancel();
            job.handle.abort();
        }
    }
}

fn conflict() -> Error {
    Error::new(
        "lifecycle_conflict",
        "An opposing Pipeline transition is in progress",
    )
}

pub fn retry_delivery(state_dir: impl AsRef<Path>, delivery_id: &str) -> Result<()> {
    State::open(state_dir.as_ref(), Limits::default())?.retry(delivery_id)
}

fn check_state_paths(prepared: &Prepared, state_dir: &Path) -> Result<()> {
    let paths = prepared
        .sources
        .values()
        .flat_map(|source| source.source.input_paths())
        .chain(
            prepared
                .sinks
                .values()
                .filter_map(|sink| sink.output_path()),
        );
    if paths
        .into_iter()
        .any(|path| path.starts_with(state_dir) || state_dir.starts_with(path))
    {
        return Err(Error::config(
            "Component path conflicts with the state directory",
        ));
    }
    Ok(())
}

async fn run_pipeline(
    prepared: Prepared,
    state: Arc<State>,
    pipeline: String,
    once: bool,
    cancel: CancellationToken,
) -> Result<()> {
    let mut sources = JoinSet::new();
    let mut sinks = JoinSet::new();
    let sink_cancel = CancellationToken::new();
    let names: Arc<[String]> = prepared.sinks.keys().cloned().collect::<Vec<_>>().into();
    for (instance, worker) in prepared.sources {
        let context = SourceContext::local(
            cancel.clone(),
            once,
            LocalSourceContext {
                state: state.clone(),
                pipeline: pipeline.clone(),
                instance,
                plugin: worker.plugin,
                sinks: names.clone(),
                processors: prepared.processors.clone(),
            },
        );
        sources.spawn(run_source(worker.source, context, once));
    }
    for (name, sink) in prepared.sinks {
        sinks.spawn(run_sink(name, sink, state.clone(), sink_cancel.clone()));
    }
    let finished = loop {
        if once && sources.is_empty() {
            let (pending, attention) = outstanding(&state, &names)?;
            if pending == 0 {
                if attention == 0 {
                    break Ok(());
                }
                break Err(Error::new(
                    "delivery_failed",
                    "Some deliveries require attention",
                ));
            }
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break Ok(()),
            result = sinks.join_next(), if !sinks.is_empty() => {
                break result.expect("worker result").map_err(Error::state)?;
            }
            result = sources.join_next(), if !sources.is_empty() => {
                if let Err(error) = result.expect("worker result").map_err(Error::state)? {
                    break Err(error);
                }
            }
            _ = state.changed.notified() => {},
            _ = tokio::time::sleep(Duration::from_millis(100)) => {},
        }
    };
    cancel.cancel();
    if tokio::time::timeout(Duration::from_secs(2), async {
        while sources.join_next().await.is_some() {}
    })
    .await
    .is_err()
    {
        sources.shutdown().await;
    }
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        while outstanding(&state, &names).is_ok_and(|(pending, _)| pending != 0) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    sink_cancel.cancel();
    if tokio::time::timeout(Duration::from_secs(6), async {
        while sinks.join_next().await.is_some() {}
    })
    .await
    .is_err()
    {
        sinks.shutdown().await;
    }
    finished
}

fn outstanding(state: &State, names: &[String]) -> Result<(i64, i64)> {
    names.iter().try_fold((0, 0), |(pending, attention), name| {
        let status = state.sink_status(name)?;
        Ok((pending + status.pending, attention + status.needs_attention))
    })
}

async fn run_source(mut source: Box<dyn Source>, context: SourceContext, once: bool) -> Result<()> {
    loop {
        if context.cancellation().is_cancelled() {
            return Ok(());
        }
        let result = source.run(&context).await;
        match result {
            Ok(_) => return Ok(()),
            Err(_) if context.cancellation().is_cancelled() => return Ok(()),
            Err(error) => {
                context.report(Some(error.code))?;
                if once || error.code == "state_io" {
                    return Err(error);
                }
                if !matches!(
                    error.code,
                    "plugin_exit"
                        | "plugin_timeout"
                        | "upstream_unavailable"
                        | "input_changed"
                        | "input_io"
                ) {
                    return Ok(());
                }
                context.wait(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn run_sink(
    name: String,
    mut sink: Box<dyn Sink>,
    state: Arc<State>,
    cancel: CancellationToken,
) -> Result<()> {
    while !cancel.is_cancelled() {
        if let Some(delivery) = state.next(&name)? {
            let result = sink.write(&delivery.record, &delivery.id).await;
            let error = result.as_ref().err().map(|err| (err.code, err.retryable));
            state.settle(&delivery, error)?;
        } else {
            tokio::select! {
                _ = cancel.cancelled() => {},
                _ = state.changed.notified() => {},
                _ = tokio::time::sleep(Duration::from_millis(100)) => {},
            }
        }
    }
    sink.close().await;
    Ok(())
}
