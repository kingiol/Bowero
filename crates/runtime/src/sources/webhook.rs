use crate::state::RECORD_LIMIT;
use crate::{ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit};
use async_trait::async_trait;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, net::SocketAddr, sync::Arc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    listen: SocketAddr,
    token: String,
    #[serde(default = "default_path")]
    path: String,
}

fn default_path() -> String {
    "/events".into()
}

struct Webhook {
    listen: SocketAddr,
    token: Arc<str>,
    path: String,
}

pub(crate) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    if !options.listen.ip().is_loopback() {
        return Err(Error::config("Webhook requires a loopback listen address"));
    }
    if !options.path.starts_with('/')
        || options
            .path
            .bytes()
            .any(|c| matches!(c, b'{' | b'}' | b'*' | b'?' | b'#') || !c.is_ascii_graphic())
    {
        return Err(Error::config("Webhook requires a literal URL path"));
    }
    Ok(Box::new(Webhook {
        listen: options.listen,
        token: crate::config::resolve_secret(&options.token)?.into(),
        path: options.path,
    }))
}

#[derive(Clone)]
struct WebhookState {
    context: SourceContext,
    token: Arc<str>,
}

#[async_trait]
impl Source for Webhook {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        let listener = tokio::net::TcpListener::bind(self.listen)
            .await
            .map_err(|_| Error::new("webhook_listen", "Could not bind the Webhook listener"))?;
        let app = Router::new()
            .route(&self.path, post(accept))
            .layer(DefaultBodyLimit::max(RECORD_LIMIT))
            .with_state(WebhookState {
                context: context.clone(),
                token: self.token.clone(),
            });
        axum::serve(listener, app)
            .with_graceful_shutdown(context.cancellation().clone().cancelled_owned())
            .await
            .map_err(|_| Error::new("webhook_listen", "Webhook listener stopped unexpectedly"))?;
        Ok(SourceExit::Stopped)
    }
}

async fn accept(State(state): State<WebhookState>, headers: HeaderMap, body: Bytes) -> Response {
    let supplied = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or("");
    if supplied.len() != state.token.len()
        || supplied
            .bytes()
            .zip(state.token.bytes())
            .fold(0, |diff, (left, right)| diff | (left ^ right))
            != 0
    {
        return reply(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    let Some(key) = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty() && s.len() <= 1024)
    else {
        return reply(StatusCode::BAD_REQUEST, "invalid_idempotency_key");
    };
    let Ok(payload) = serde_json::from_slice::<Value>(&body) else {
        return reply(StatusCode::BAD_REQUEST, "invalid_json");
    };
    if state.context.cancellation().is_cancelled() {
        return unavailable("stopped");
    }
    let input = InputRecord {
        external_id: key.into(),
        kind: Kind::Event,
        data_type: "webhook.event.v1".into(),
        occurred_at: None,
        payload,
        attributes: BTreeMap::new(),
    };
    match state.context.try_accept(input, None) {
        Ok(()) => reply(StatusCode::ACCEPTED, "accepted"),
        Err(error) => match error.code {
            "identity_conflict" => reply(StatusCode::CONFLICT, error.code),
            "record_too_large" => reply(StatusCode::PAYLOAD_TOO_LARGE, error.code),
            "capacity_reached" | "state_io" | "plugin_exit" => unavailable(error.code),
            _ => reply(StatusCode::BAD_REQUEST, error.code),
        },
    }
}

fn reply(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({"code":code}))).into_response()
}

fn unavailable(code: &str) -> Response {
    let mut response = reply(StatusCode::SERVICE_UNAVAILABLE, code);
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Limits, State as RuntimeState};
    use axum::http::HeaderValue;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn capacity_returns_service_unavailable_and_accepts_replay() {
        let directory = tempfile::tempdir().unwrap();
        let db = Arc::new(
            RuntimeState::open(
                directory.path(),
                Limits {
                    records: 1,
                    bytes: 4096,
                },
            )
            .unwrap(),
        );
        let state = WebhookState {
            context: SourceContext::local(
                CancellationToken::new(),
                false,
                crate::components::LocalSourceContext {
                    state: db.clone(),
                    pipeline: "webhook".into(),
                    instance: "source".into(),
                    plugin: "http_webhook".into(),
                    sinks: vec!["db".into()].into(),
                    processors: Vec::new().into(),
                },
            ),
            token: "token".into(),
        };
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer token"),
        );
        headers.insert("idempotency-key", HeaderValue::from_static("first"));
        let body = Bytes::from_static(b"{\"title\":\"first\"}");
        for _ in 0..2 {
            let response = accept(State(state.clone()), headers.clone(), body.clone()).await;
            assert_eq!(response.status(), StatusCode::ACCEPTED);
        }
        headers.insert("idempotency-key", HeaderValue::from_static("second"));
        let response = accept(State(state.clone()), headers.clone(), body.clone()).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers()[header::RETRY_AFTER], "1");

        let delivery = db.next("db").unwrap().unwrap();
        assert_eq!(delivery.record.source.external_id, "first");
        db.settle(&delivery, None).unwrap();
        let response = accept(State(state), headers, body).await;
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        assert_eq!(
            db.next("db").unwrap().unwrap().record.source.external_id,
            "second"
        );
    }
}
