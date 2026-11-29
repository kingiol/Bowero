use crate::{
    DataRecord, Error, InputRecord, Kind, Result,
    config::{Spec, resolved_path},
    model::digest_json,
    plugins,
    state::{RECORD_LIMIT, State, private_dirs, private_file, sqlite},
};
use async_trait::async_trait;
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

pub struct ComponentConfig {
    pub instance_id: String,
    pub base_dir: PathBuf,
    spec: Spec,
}

impl ComponentConfig {
    pub fn options<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        self.spec.parse()
    }

    pub fn path(&self, path: impl AsRef<Path>) -> Result<PathBuf> {
        resolved_path(&self.base_dir.join(path))
    }
}

#[async_trait]
pub trait Source: Send {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit>;

    fn finite(&self) -> bool {
        false
    }

    fn component_type(&self) -> Option<&str> {
        None
    }

    fn input_paths(&self) -> Vec<&Path> {
        Vec::new()
    }

    fn binding_key(&self) -> Option<&str> {
        None
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SourceExit {
    Finished,
    Stopped,
}

#[derive(Debug)]
pub struct SinkFailure {
    pub code: &'static str,
    pub retryable: bool,
}

#[async_trait]
pub trait Sink: Send {
    async fn write(
        &mut self,
        record: &DataRecord,
        delivery_id: &str,
    ) -> std::result::Result<(), SinkFailure>;

    async fn close(&mut self) {}

    fn output_path(&self) -> Option<&Path> {
        None
    }

    fn binding_key(&self) -> Option<&str> {
        None
    }
}

pub trait Processor: Send + Sync {
    fn process(&self, record: DataRecord) -> Result<Option<DataRecord>>;
}

type Factory<T> = Arc<dyn Fn(&ComponentConfig) -> Result<T> + Send + Sync>;
type SourceFactories = BTreeMap<String, Factory<Box<dyn Source>>>;
type SinkFactories = BTreeMap<String, Factory<Box<dyn Sink>>>;
type ProcessorFactories = BTreeMap<String, Factory<Arc<dyn Processor>>>;

#[derive(Clone)]
pub struct Registry {
    sources: SourceFactories,
    sinks: SinkFactories,
    processors: ProcessorFactories,
}

impl Default for Registry {
    fn default() -> Self {
        let mut registry = Self {
            sources: BTreeMap::new(),
            sinks: BTreeMap::new(),
            processors: BTreeMap::new(),
        };
        registry
            .register_source("local_jsonl", |config| {
                let options: FileOptions = config.options()?;
                let path = config.path(options.path)?;
                if !path.is_file() {
                    return Err(Error::config(
                        "local_jsonl requires an existing regular input file",
                    ));
                }
                Ok(Box::new(LocalJsonl { path }))
            })
            .expect("unique built-in type");
        registry
            .register_source("external", plugins::source)
            .expect("unique built-in type");
        registry
            .register_sink("external", plugins::sink)
            .expect("unique built-in type");
        registry
            .register_sink("jsonl", |config| {
                let options: FileOptions = config.options()?;
                Ok(Box::new(JsonlSink {
                    path: config.path(options.path)?,
                    output: None,
                }))
            })
            .expect("unique built-in type");
        registry
            .register_sink("sqlite", |config| {
                let options: FileOptions = config.options()?;
                Ok(Box::new(SqliteSink {
                    path: config.path(options.path)?,
                    output: None,
                }))
            })
            .expect("unique built-in type");
        registry
            .register_processor("filter_kind", |config| {
                let options: FilterKind = config.options()?;
                Ok(Arc::new(options))
            })
            .expect("unique built-in type");
        crate::sources::register(&mut registry);
        registry
    }
}

impl Registry {
    pub fn register_source(
        &mut self,
        kind: &str,
        factory: impl Fn(&ComponentConfig) -> Result<Box<dyn Source>> + Send + Sync + 'static,
    ) -> Result<()> {
        register(&mut self.sources, kind, Arc::new(factory))
    }

    pub fn register_sink(
        &mut self,
        kind: &str,
        factory: impl Fn(&ComponentConfig) -> Result<Box<dyn Sink>> + Send + Sync + 'static,
    ) -> Result<()> {
        register(&mut self.sinks, kind, Arc::new(factory))
    }

    pub fn register_processor(
        &mut self,
        kind: &str,
        factory: impl Fn(&ComponentConfig) -> Result<Arc<dyn Processor>> + Send + Sync + 'static,
    ) -> Result<()> {
        register(&mut self.processors, kind, Arc::new(factory))
    }

    pub(crate) fn source(&self, name: String, spec: Spec, base: &Path) -> Result<Box<dyn Source>> {
        instantiate(&self.sources, name, spec, base)
    }

    pub(crate) fn sink(&self, name: String, spec: Spec, base: &Path) -> Result<Box<dyn Sink>> {
        instantiate(&self.sinks, name, spec, base)
    }

    pub(crate) fn processor(&self, spec: Spec, base: &Path) -> Result<Arc<dyn Processor>> {
        instantiate(&self.processors, spec.kind.clone(), spec, base)
    }
}

fn register<T>(
    factories: &mut BTreeMap<String, Factory<T>>,
    kind: &str,
    factory: Factory<T>,
) -> Result<()> {
    if kind.is_empty() || factories.contains_key(kind) {
        return Err(Error::config("Invalid or duplicate component type"));
    }
    factories.insert(kind.into(), factory);
    Ok(())
}

fn instantiate<T>(
    factories: &BTreeMap<String, Factory<T>>,
    name: String,
    spec: Spec,
    base: &Path,
) -> Result<T> {
    let factory = factories
        .get(&spec.kind)
        .ok_or_else(|| Error::config(format!("Unknown component type {}", spec.kind)))?;
    factory(&ComponentConfig {
        instance_id: name,
        base_dir: base.into(),
        spec,
    })
}

#[derive(Clone)]
pub struct SourceContext {
    pub(crate) cancel: CancellationToken,
    once: bool,
    backend: SourceBackend,
}

#[derive(Clone)]
enum SourceBackend {
    Local(Arc<LocalSourceContext>),
    Plugin(Arc<plugins::SourceConnection>),
}

pub(crate) struct LocalSourceContext {
    pub(crate) state: Arc<State>,
    pub(crate) pipeline: String,
    pub(crate) instance: String,
    pub(crate) plugin: String,
    pub(crate) sinks: Arc<[String]>,
    pub(crate) processors: Arc<[Arc<dyn Processor>]>,
}

impl SourceContext {
    pub(crate) fn local(cancel: CancellationToken, once: bool, local: LocalSourceContext) -> Self {
        Self {
            cancel,
            once,
            backend: SourceBackend::Local(Arc::new(local)),
        }
    }

    pub(crate) fn plugin(
        cancel: CancellationToken,
        once: bool,
        connection: Arc<plugins::SourceConnection>,
    ) -> Self {
        Self {
            cancel,
            once,
            backend: SourceBackend::Plugin(connection),
        }
    }

    pub fn cancellation(&self) -> &CancellationToken {
        &self.cancel
    }

    pub(crate) fn is_once(&self) -> bool {
        self.once
    }

    pub fn cursor(&self) -> Result<Option<Value>> {
        match &self.backend {
            SourceBackend::Local(local) => local.state.cursor(&local.instance),
            SourceBackend::Plugin(connection) => connection.call("source.cursor", Value::Null),
        }
    }

    pub fn checkpoint(&self, cursor: &Value) -> Result<()> {
        match &self.backend {
            SourceBackend::Local(local) => local.state.checkpoint(&local.instance, cursor),
            SourceBackend::Plugin(connection) => {
                connection.call("source.checkpoint", cursor.clone())
            }
        }
    }

    pub fn report(&self, error_code: Option<&str>) -> Result<()> {
        match &self.backend {
            SourceBackend::Local(local) => local.state.source_error(&local.instance, error_code),
            SourceBackend::Plugin(connection) => {
                connection.call("source.report", json!(error_code))
            }
        }
    }

    pub fn try_accept(&self, input: InputRecord, cursor: Option<&Value>) -> Result<()> {
        if input.external_id.is_empty()
            || input.external_id.len() > 1024
            || input.data_type.is_empty()
            || input.data_type.len() > 256
        {
            return Err(Error::new(
                "invalid_record",
                "Missing or invalid source ID or record type",
            ));
        }
        let local = match &self.backend {
            SourceBackend::Local(local) => local,
            SourceBackend::Plugin(connection) => {
                return connection
                    .call("source.accept", json!({"record": input, "cursor": cursor}));
            }
        };
        let fingerprint = digest_json(&input);
        local.state.accept(
            DataRecord::from_input(&local.pipeline, &local.instance, &local.plugin, input),
            &fingerprint,
            cursor,
            &local.sinks,
            |original| {
                if local.processors.is_empty() {
                    return Ok(Some(original));
                }
                let mut current = original.clone();
                for processor in local.processors.iter() {
                    let Some(next) = processor.process(current)? else {
                        return Ok(None);
                    };
                    current = next;
                }
                current.version = original.version;
                current.id = original.id;
                current.source = original.source;
                current.pipeline_id = original.pipeline_id;
                current.ingested_at = original.ingested_at;
                current.raw = (current.payload != original.payload).then_some(original.payload);
                Ok(Some(current))
            },
        )
    }

    pub async fn accept(&self, input: InputRecord, cursor: Option<&Value>) -> Result<()> {
        loop {
            if self.cancel.is_cancelled() {
                return Err(Error::new("stopped", "Pipeline stopped"));
            }
            match self.try_accept(input.clone(), cursor) {
                Err(error) if error.code == "capacity_reached" => {
                    self.check_full_run_once()?;
                    self.wait(Duration::from_millis(100)).await
                }
                result => return result,
            }
        }
    }

    pub async fn wait(&self, duration: Duration) {
        tokio::select! {
            _ = self.cancel.cancelled() => {},
            _ = tokio::time::sleep(duration) => {},
        }
    }

    pub(crate) async fn wait_for_capacity(&self) -> Result<()> {
        while !self.has_capacity()? {
            if self.cancel.is_cancelled() {
                return Err(Error::new("stopped", "Pipeline stopped"));
            }
            self.check_full_run_once()?;
            self.wait(Duration::from_millis(100)).await;
        }
        Ok(())
    }

    fn check_full_run_once(&self) -> Result<()> {
        if self.once && !self.has_pending()? {
            return Err(Error::new(
                "delivery_failed",
                "Queue is full of deliveries requiring attention",
            ));
        }
        Ok(())
    }

    pub(crate) fn has_capacity(&self) -> Result<bool> {
        match &self.backend {
            SourceBackend::Local(local) => local.state.has_capacity(),
            SourceBackend::Plugin(connection) => connection.call("source.capacity", Value::Null),
        }
    }

    pub(crate) fn has_pending(&self) -> Result<bool> {
        match &self.backend {
            SourceBackend::Local(local) => local.state.has_pending(),
            SourceBackend::Plugin(connection) => connection.call("source.pending", Value::Null),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileOptions {
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilterKind {
    kind: Kind,
}

impl Processor for FilterKind {
    fn process(&self, record: DataRecord) -> Result<Option<DataRecord>> {
        Ok((record.kind == self.kind).then_some(record))
    }
}

struct LocalJsonl {
    path: PathBuf,
}

#[async_trait]
impl Source for LocalJsonl {
    fn finite(&self) -> bool {
        true
    }

    fn input_paths(&self) -> Vec<&Path> {
        vec![&self.path]
    }

    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        let mut source = tokio::fs::File::open(&self.path)
            .await
            .map_err(input_error)?;
        let before = source.metadata().await.map_err(input_error)?;
        let mut snapshot = tokio::fs::File::from_std(tempfile::tempfile().map_err(input_error)?);
        let mut digest = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let n = tokio::select! {
                _ = context.cancellation().cancelled() => return Ok(SourceExit::Stopped),
                n = source.read(&mut buffer) => n.map_err(input_error)?,
            };
            if n == 0 {
                break;
            }
            snapshot
                .write_all(&buffer[..n])
                .await
                .map_err(input_error)?;
            digest.update(&buffer[..n]);
        }
        let after = source.metadata().await.map_err(input_error)?;
        if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
            return Err(Error::new(
                "input_changed",
                "Local input changed during snapshot",
            ));
        }
        snapshot.rewind().await.map_err(input_error)?;
        let identity = format!("{:x}", digest.finalize());
        let cursor = context.cursor()?;
        let skip = cursor
            .as_ref()
            .filter(|value| value["snapshot"] == identity)
            .and_then(|value| value["line"].as_u64())
            .unwrap_or(0);
        let mut reader = BufReader::new(snapshot);
        let mut line = 0_u64;
        while let Some(frame) = plugins::read_line(&mut reader, RECORD_LIMIT)
            .await
            .map_err(input_error)?
        {
            if context.cancellation().is_cancelled() {
                return Ok(SourceExit::Stopped);
            }
            line += 1;
            if line <= skip {
                continue;
            }
            let payload = serde_json::from_slice(&frame).map_err(|_| {
                Error::new(
                    "invalid_jsonl",
                    format!("Invalid input record on line {line}"),
                )
            })?;
            let input = InputRecord {
                external_id: format!("{identity}:{line}"),
                kind: Kind::Snapshot,
                data_type: "local.jsonl.v1".into(),
                occurred_at: None,
                payload,
                attributes: BTreeMap::new(),
            };
            context
                .accept(input, Some(&json!({"snapshot": identity, "line": line})))
                .await?;
        }
        Ok(SourceExit::Finished)
    }
}

fn input_error(_: std::io::Error) -> Error {
    Error::new("input_io", "Could not read the local input snapshot")
}

struct JsonlSink {
    path: PathBuf,
    output: Option<File>,
}

#[async_trait]
impl Sink for JsonlSink {
    fn output_path(&self) -> Option<&Path> {
        Some(&self.path)
    }

    async fn write(
        &mut self,
        record: &DataRecord,
        _: &str,
    ) -> std::result::Result<(), SinkFailure> {
        if self.output.is_none() {
            self.output = Some(open_jsonl(&self.path)?);
        }
        let file = self.output.as_mut().expect("output opened");
        let mut line = serde_json::to_vec(record).expect("serializable record");
        line.push(b'\n');
        if file.write_all(&line).and_then(|_| file.sync_all()).is_err() {
            self.output = None;
            return Err(sink_io());
        }
        Ok(())
    }
}

fn open_jsonl(path: &Path) -> std::result::Result<File, SinkFailure> {
    let parent = path.parent().expect("resolved path parent");
    private_dirs(parent).map_err(|_| sink_io())?;
    let new = !path.exists();
    let mut file = private_file(path).map_err(|_| sink_io())?;
    file.try_lock().map_err(|_| sink_io())?;
    if new {
        File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| sink_io())?;
    }
    let len = file.metadata().map_err(|_| sink_io())?.len();
    if len != 0 {
        let offset = len.saturating_sub((RECORD_LIMIT * 2 + 2) as u64);
        file.seek(SeekFrom::Start(offset)).map_err(|_| sink_io())?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail).map_err(|_| sink_io())?;
        match tail.iter().rposition(|&byte| byte == b'\n') {
            Some(end) => {
                let start = tail[..end]
                    .iter()
                    .rposition(|&byte| byte == b'\n')
                    .map_or(0, |i| i + 1);
                if (start == 0 && offset != 0)
                    || serde_json::from_slice::<DataRecord>(&tail[start..end]).is_err()
                {
                    return Err(SinkFailure {
                        code: "corrupt_jsonl",
                        retryable: false,
                    });
                }
                if offset + end as u64 + 1 < len {
                    file.set_len(offset + end as u64 + 1)
                        .map_err(|_| sink_io())?;
                }
            }
            None if offset == 0 => file.set_len(0).map_err(|_| sink_io())?,
            None => {
                return Err(SinkFailure {
                    code: "corrupt_jsonl",
                    retryable: false,
                });
            }
        }
    }
    file.seek(SeekFrom::End(0)).map_err(|_| sink_io())?;
    Ok(file)
}

struct SqliteSink {
    path: PathBuf,
    output: Option<(Connection, File)>,
}

#[async_trait]
impl Sink for SqliteSink {
    fn output_path(&self) -> Option<&Path> {
        Some(&self.path)
    }

    async fn write(
        &mut self,
        record: &DataRecord,
        _: &str,
    ) -> std::result::Result<(), SinkFailure> {
        if self.output.is_none() {
            let lock = lock_sqlite_output(&self.path).map_err(|_| sink_io())?;
            let db = open_record_store(&self.path).map_err(|_| sink_io())?;
            self.output = Some((db, lock));
        }
        let (db, _) = self.output.as_ref().expect("output opened");
        let body = serde_json::to_string(record).expect("serializable record");
        let kind = serde_json::to_value(record.kind).expect("serializable kind");
        db.execute(
            "INSERT INTO records VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO NOTHING",
            params![
                record.id,
                record.source.instance_id,
                kind.as_str(),
                record.data_type,
                record.ingested_at.to_rfc3339(),
                body
            ],
        )
        .map_err(|_| sink_io())?;
        Ok(())
    }
}

pub(crate) fn lock_sqlite_output(path: &Path) -> Result<File> {
    private_dirs(path.parent().expect("resolved output parent")).map_err(Error::state)?;
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".bowero-lock");
    let lock = private_file(Path::new(&lock_path)).map_err(Error::state)?;
    lock.try_lock().map_err(Error::state)?;
    Ok(lock)
}

pub(crate) fn open_record_store(path: &Path) -> Result<Connection> {
    private_file(path).map_err(Error::state)?;
    let db = sqlite(path).map_err(Error::state)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS records (
            id TEXT PRIMARY KEY, source_instance_id TEXT NOT NULL, kind TEXT NOT NULL,
            data_type TEXT NOT NULL, ingested_at TEXT NOT NULL, record_json TEXT NOT NULL
        )",
    )
    .map_err(Error::state)?;
    Ok(db)
}

fn sink_io() -> SinkFailure {
    SinkFailure {
        code: "sink_io",
        retryable: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Limits;

    #[tokio::test]
    async fn finite_source_fails_when_only_deliveries_requiring_attention_fill_the_queue() {
        let directory = tempfile::tempdir().unwrap();
        let state = Arc::new(
            State::open(
                directory.path(),
                Limits {
                    records: 1,
                    bytes: 4096,
                },
            )
            .unwrap(),
        );
        let context = SourceContext::local(
            CancellationToken::new(),
            true,
            LocalSourceContext {
                state: state.clone(),
                pipeline: "fixture".into(),
                instance: "input".into(),
                plugin: "fixture".into(),
                sinks: vec!["db".into()].into(),
                processors: Vec::new().into(),
            },
        );
        context
            .try_accept(
                InputRecord {
                    external_id: "1".into(),
                    kind: Kind::Snapshot,
                    data_type: "fixture.v1".into(),
                    occurred_at: None,
                    payload: Value::Null,
                    attributes: BTreeMap::new(),
                },
                None,
            )
            .unwrap();
        let delivery = state.next("db").unwrap().unwrap();
        state
            .settle(&delivery, Some(("invalid_sink", false)))
            .unwrap();
        let result = tokio::time::timeout(Duration::from_secs(1), context.wait_for_capacity())
            .await
            .unwrap();
        assert_eq!(result.unwrap_err().code, "delivery_failed");
    }
}
