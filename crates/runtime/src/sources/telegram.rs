use super::http;
use crate::{ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit};
use async_trait::async_trait;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    token: String,
    #[serde(default = "default_timeout")]
    poll_timeout_seconds: u64,
}

fn default_timeout() -> u64 {
    25
}

struct Telegram {
    url: String,
    timeout: u64,
    client: Client,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    let token = crate::config::resolve_secret(&options.token)?;
    let valid_token = token.split_once(':').is_some_and(|(id, value)| {
        !id.is_empty()
            && id.bytes().all(|c| c.is_ascii_digit())
            && !value.is_empty()
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    });
    if !valid_token || !(1..=60).contains(&options.poll_timeout_seconds) {
        return Err(Error::config(
            "Telegram requires a Bot token and a valid long polling timeout",
        ));
    }
    Ok(Box::new(Telegram {
        url: format!("https://api.telegram.org/bot{token}/getUpdates"),
        timeout: options.poll_timeout_seconds,
        client: http::client()?,
    }))
}

#[derive(Deserialize)]
struct Updates {
    ok: bool,
    result: Option<Vec<Value>>,
    parameters: Option<Parameters>,
}

#[derive(Deserialize)]
struct Parameters {
    retry_after: Option<u64>,
}

#[async_trait]
impl Source for Telegram {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        let mut cursor = context.cursor()?;
        while !context.cancellation().is_cancelled() {
            let offset = cursor.as_ref().and_then(current_offset);
            let mut payload = json!({"timeout":self.timeout,"limit":100});
            if let Some(offset) = offset {
                payload["offset"] = json!(offset);
            }
            let response = http::send(self.client.post(&self.url).json(&payload), context).await?;
            let status = response.status();
            if status.is_server_error() {
                return Err(http::unavailable());
            }
            let retry = http::retry_after(response.headers());
            let updates: Updates = http::read(response, context).await?;
            if status == StatusCode::TOO_MANY_REQUESTS {
                let hint = updates
                    .parameters
                    .and_then(|p| p.retry_after)
                    .map(Duration::from_secs);
                context.report(Some("rate_limited"))?;
                context
                    .wait(retry.or(hint).unwrap_or(Duration::from_secs(60)))
                    .await;
                continue;
            }
            if !updates.ok || !status.is_success() {
                return Err(Error::new(
                    "telegram_access",
                    "Telegram rejected long polling",
                ));
            }
            for update in updates.result.unwrap_or_default() {
                let id = update["update_id"]
                    .as_i64()
                    .filter(|id| *id >= 0 && *id < i64::MAX)
                    .ok_or_else(|| {
                        Error::new("upstream_response", "Telegram update is missing its ID")
                    })?;
                let next = json!({"offset":id + 1, "received_at":Utc::now()});
                let input = InputRecord {
                    external_id: id.to_string(),
                    kind: Kind::Event,
                    data_type: "telegram.update.v1".into(),
                    occurred_at: None,
                    payload: update,
                    attributes: BTreeMap::new(),
                };
                context.accept(input, Some(&next)).await?;
                cursor = Some(next);
            }
            context.report(None)?;
        }
        Ok(SourceExit::Stopped)
    }
}

fn current_offset(cursor: &Value) -> Option<i64> {
    let received_at: DateTime<Utc> = cursor["received_at"].as_str()?.parse().ok()?;
    (Utc::now() - received_at < ChronoDuration::hours(24))
        .then(|| cursor["offset"].as_i64())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Limits, State};
    use axum::{Json, Router, extract::State as AxumState, routing::post};
    use std::sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    };
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn offset_only_confirms_committed_updates() {
        let acknowledged = Arc::new(AtomicI64::new(0));
        let router = Router::new()
            .route(
                "/",
                post(
                    |AxumState(acknowledged): AxumState<Arc<AtomicI64>>,
                     Json(request): Json<Value>| async move {
                        let offset = request["offset"].as_i64().unwrap_or(0);
                        if offset == 0 {
                            return Json(
                                json!({"ok":true,"result":[{"update_id":1},{"update_id":2}]}),
                            );
                        }
                        acknowledged.store(offset, Ordering::Relaxed);
                        tokio::time::sleep(Duration::from_millis(30)).await;
                        Json(json!({"ok":true,"result":[]}))
                    },
                ),
            )
            .with_state(acknowledged.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let mock = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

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
            false,
            crate::components::LocalSourceContext {
                state: state.clone(),
                pipeline: "telegram".into(),
                instance: "source".into(),
                plugin: "telegram_bot".into(),
                sinks: vec!["db".into()].into(),
                processors: Vec::new().into(),
            },
        );
        let cancel = context.cancel.clone();
        let mut source = Telegram {
            url,
            timeout: 1,
            client: http::client().unwrap(),
        };
        let task = tokio::spawn(async move { source.run(&context).await });
        tokio::time::timeout(Duration::from_secs(4), async {
            while state.cursor("source").unwrap().is_none() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(state.cursor("source").unwrap().unwrap()["offset"], 2);
            assert_eq!(acknowledged.load(Ordering::Relaxed), 0);
            let delivery = state.next("db").unwrap().unwrap();
            state.settle(&delivery, None).unwrap();
            while acknowledged.load(Ordering::Relaxed) == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(acknowledged.load(Ordering::Relaxed), 3);
            assert_eq!(state.cursor("source").unwrap().unwrap()["offset"], 3);
        })
        .await
        .unwrap();
        cancel.cancel();
        let _ = task.await.unwrap();
        mock.abort();
    }
}
