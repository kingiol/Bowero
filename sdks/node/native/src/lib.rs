use bowero_embedded::Embedded;
use napi::bindgen_prelude::*;
use napi_derive::napi;
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

#[napi]
pub struct NativeRuntime(Arc<Embedded>);

#[napi]
impl NativeRuntime {
    #[napi(factory)]
    pub async fn open(
        config: String,
        state_dir: String,
        records_sink: Option<String>,
    ) -> Result<Self> {
        tokio::task::spawn_blocking(move || {
            Embedded::open(
                Path::new(&config),
                Path::new(&state_dir),
                records_sink.as_deref(),
            )
            .map(|runtime| Self(Arc::new(runtime)))
            .map_err(|error| Error::from_reason(encode(Err(error))))
        })
        .await
        .map_err(join_error)?
    }

    #[napi]
    pub async fn start(&self, once: bool) -> Result<String> {
        self.call(move |runtime| runtime.start(once).map(|()| Value::Null))
            .await
    }

    #[napi]
    pub async fn stop(&self) -> Result<String> {
        self.call(|runtime| runtime.stop().map(|()| Value::Null))
            .await
    }

    #[napi]
    pub async fn status(&self) -> Result<String> {
        self.call(|runtime| runtime.status().map(|status| json!(status)))
            .await
    }

    #[napi]
    pub async fn records(&self, cursor: Option<String>, limit: u32) -> Result<String> {
        self.call(move |runtime| {
            runtime
                .records(cursor.as_deref(), limit as usize)
                .map(|page| json!(page))
        })
        .await
    }

    #[napi]
    pub async fn close(&self) -> Result<String> {
        self.call(|runtime| runtime.close().map(|()| Value::Null))
            .await
    }
}

impl NativeRuntime {
    async fn call(
        &self,
        operation: impl FnOnce(&Embedded) -> bowero_runtime::Result<Value> + Send + 'static,
    ) -> Result<String> {
        let runtime = self.0.clone();
        tokio::task::spawn_blocking(move || encode(operation(&runtime)))
            .await
            .map_err(join_error)
    }
}

fn encode(result: bowero_runtime::Result<Value>) -> String {
    match result {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": { "code": error.code, "message": error.message } }),
    }
    .to_string()
}

fn join_error(_: tokio::task::JoinError) -> Error {
    Error::from_reason("The embedded runtime task failed")
}
