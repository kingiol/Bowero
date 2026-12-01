mod ffi;

use bowero_runtime::{
    Error, LoadedPipeline, RecordFeed, RecordPage, Registry, Result, Runtime, Status,
};
use std::{path::Path, sync::Mutex};

pub struct Embedded {
    pipeline: Mutex<Option<Pipeline>>,
}

struct Pipeline {
    runtime: Runtime,
    feed: Option<RecordFeed>,
    executor: tokio::runtime::Runtime,
}

impl Embedded {
    pub fn open(config: &Path, state_dir: &Path, records_sink: Option<&str>) -> Result<Self> {
        let executor = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|_| Error::new("runtime_init", "Could not create the runtime executor"))?;
        let pipeline = {
            let _entered = executor.enter();
            let loaded = LoadedPipeline::load(config, Registry::default())?;
            let runtime = Runtime::open(loaded, state_dir)?;
            let feed = records_sink
                .map(|sink| runtime.record_feed(sink))
                .transpose()?;
            (runtime, feed)
        };
        let (runtime, feed) = pipeline;
        Ok(Self {
            pipeline: Mutex::new(Some(Pipeline {
                runtime,
                feed,
                executor,
            })),
        })
    }

    pub fn start(&self, once: bool) -> Result<()> {
        self.with_pipeline(|pipeline| {
            pipeline
                .executor
                .block_on(pipeline.runtime.start(once))
                .map(|_| ())
        })
    }

    pub fn status(&self) -> Result<Status> {
        self.with_pipeline(|pipeline| pipeline.runtime.status())
    }

    pub fn stop(&self) -> Result<()> {
        self.with_pipeline(|pipeline| {
            pipeline
                .executor
                .block_on(pipeline.runtime.stop())
                .map(|_| ())
        })
    }

    pub fn records(&self, cursor: Option<&str>, limit: usize) -> Result<RecordPage> {
        self.with_pipeline(|pipeline| {
            pipeline
                .feed
                .as_ref()
                .ok_or_else(|| Error::new("record_feed_disabled", "No record feed is enabled"))?
                .page(cursor, limit)
        })
    }

    pub fn close(&self) -> Result<()> {
        let mut pipeline = self.pipeline.lock().map_err(|_| lock_error())?;
        match pipeline.take() {
            Some(pipeline) => pipeline.executor.block_on(pipeline.runtime.shutdown()),
            None => Ok(()),
        }
    }

    fn with_pipeline<T>(&self, operation: impl FnOnce(&Pipeline) -> Result<T>) -> Result<T> {
        let pipeline = self.pipeline.lock().map_err(|_| lock_error())?;
        let pipeline = pipeline
            .as_ref()
            .ok_or_else(|| Error::new("runtime_closed", "The embedded runtime is closed"))?;
        let _entered = pipeline.executor.enter();
        operation(pipeline)
    }
}

impl Drop for Embedded {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

fn lock_error() -> Error {
    Error::new("runtime_state", "Could not lock the embedded runtime")
}
