use crate::{Error, Result, SourceContext};
use reqwest::{Client, RequestBuilder, Response, header::HeaderMap};
use serde::de::DeserializeOwned;
use std::time::Duration;

pub fn client() -> Result<Client> {
    Client::builder()
        .user_agent(concat!("bowero/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(90))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| unavailable())
}

pub async fn send(request: RequestBuilder, context: &SourceContext) -> Result<Response> {
    tokio::select! {
        _ = context.cancellation().cancelled() => Err(Error::new("stopped", "Pipeline stopped")),
        result = request.send() => result.map_err(|_| unavailable()),
    }
}

pub async fn read<T: DeserializeOwned>(response: Response, context: &SourceContext) -> Result<T> {
    let body = read_bytes(response, context).await?;
    serde_json::from_slice(&body)
        .map_err(|_| Error::new("upstream_response", "Upstream returned an invalid response"))
}

pub async fn read_bytes(mut response: Response, context: &SourceContext) -> Result<Vec<u8>> {
    const MAX_BYTES: usize = 32 * 1024 * 1024;
    let mut body = Vec::new();
    loop {
        let chunk = tokio::select! {
            _ = context.cancellation().cancelled() => return Err(Error::new("stopped", "Pipeline stopped")),
            chunk = response.chunk() => chunk.map_err(|_| unavailable())?,
        };
        let Some(chunk) = chunk else {
            break;
        };
        if body.len() + chunk.len() > MAX_BYTES {
            return Err(Error::new(
                "upstream_response",
                "Upstream response exceeds the size limit",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let value = headers.get("retry-after")?.to_str().ok()?;
    value
        .parse::<u64>()
        .ok()
        .map(|n| Duration::from_secs(n.max(1)))
}

pub fn unavailable() -> Error {
    Error::new(
        "upstream_unavailable",
        "Could not reach the upstream service",
    )
}
