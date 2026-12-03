use super::http;
use crate::model::digest_json;
use crate::{ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{cmp::Ordering, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    channel_id: String,
    token: String,
    #[serde(default = "default_interval")]
    poll_interval_seconds: u64,
}

fn default_interval() -> u64 {
    30
}

struct Slack {
    client: Client,
    url: String,
    channel_id: String,
    token: String,
    interval: Duration,
}

#[derive(Default, Deserialize, Serialize)]
struct Cursor {
    oldest_ts: Option<String>,
    scan: Option<Scan>,
    #[serde(rename = "page_cursor", skip_serializing)]
    legacy_page_cursor: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Scan {
    next_cursor: String,
    newest_ts: Option<String>,
}

#[derive(Deserialize)]
struct History {
    ok: bool,
    #[serde(default)]
    messages: Vec<Value>,
    #[serde(default)]
    response_metadata: Metadata,
    error: Option<String>,
}

#[derive(Default, Deserialize)]
struct Metadata {
    next_cursor: Option<String>,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    if options.channel_id.is_empty()
        || !options
            .channel_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric())
        || !(1..=86_400).contains(&options.poll_interval_seconds)
    {
        return Err(Error::config(
            "Slack requires a valid channel ID and poll interval",
        ));
    }
    let token = crate::config::resolve_secret(&options.token)?;
    if token.is_empty() || token.contains(['\r', '\n']) {
        return Err(Error::config("Slack requires a valid token"));
    }
    Ok(Box::new(Slack {
        client: http::client()?,
        url: "https://slack.com/api/conversations.history".into(),
        channel_id: options.channel_id,
        token,
        interval: Duration::from_secs(options.poll_interval_seconds),
    }))
}

#[async_trait]
impl Source for Slack {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        while !context.cancellation().is_cancelled() {
            context.wait_for_capacity().await?;
            match self.poll(context).await {
                Ok(()) => context.report(None)?,
                Err(error)
                    if error.code == "upstream_unavailable" || error.code == "rate_limited" =>
                {
                    context.report(Some(error.code))?
                }
                Err(error) => return Err(error),
            }
            context.wait(self.interval).await;
        }
        Ok(SourceExit::Stopped)
    }
}

impl Slack {
    async fn poll(&self, context: &SourceContext) -> Result<()> {
        let mut cursor = context
            .cursor()?
            .and_then(|value| serde_json::from_value::<Cursor>(value).ok())
            .unwrap_or_default();
        if cursor
            .legacy_page_cursor
            .take()
            .is_some_and(|value| !value.is_empty())
        {
            // Older versions overwrote the scan's starting boundary mid-page.
            cursor.oldest_ts = None;
        }
        let mut request = self
            .client
            .get(&self.url)
            .bearer_auth(&self.token)
            .query(&[("channel", self.channel_id.as_str()), ("limit", "200")]);
        if let Some(oldest_ts) = cursor.oldest_ts.as_deref() {
            request = request.query(&[("oldest", oldest_ts)]);
        }
        if let Some(scan) = &cursor.scan {
            request = request.query(&[("cursor", &scan.next_cursor)]);
        }
        let response = http::send(request, context).await?;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            context.report(Some("rate_limited"))?;
            context
                .wait(http::retry_after(response.headers()).unwrap_or(self.interval))
                .await;
            return Err(Error::new("rate_limited", "Slack rate limited the request"));
        }
        if response.status().is_server_error() || response.status() == StatusCode::REQUEST_TIMEOUT {
            return Err(http::unavailable());
        }
        if response.status() == StatusCode::UNAUTHORIZED
            || response.status() == StatusCode::FORBIDDEN
        {
            return Err(Error::new(
                "slack_access",
                "Slack rejected the channel request",
            ));
        }
        if !response.status().is_success() {
            return Err(Error::new(
                "slack_response",
                "Slack returned an unexpected response",
            ));
        }
        let history: History = http::read(response, context).await?;
        if !history.ok {
            if history.error.as_deref() == Some("invalid_cursor") && cursor.scan.take().is_some() {
                return context.checkpoint(&json!(cursor));
            }
            return Err(Error::new(
                "slack_access",
                "Slack rejected the channel request",
            ));
        }
        let mut messages = history.messages;
        messages.sort_by(compare_timestamps);
        let mut newest_ts = cursor.scan.and_then(|scan| scan.newest_ts);
        for message in messages {
            let input = message_record(&message)?;
            newest_ts = newest_ts.max(message["ts"].as_str().map(str::to_owned));
            context.accept(input, None).await?;
        }
        let next_cursor = history
            .response_metadata
            .next_cursor
            .filter(|cursor| !cursor.is_empty());
        if let Some(next_cursor) = next_cursor {
            cursor.scan = Some(Scan {
                next_cursor,
                newest_ts,
            });
        } else {
            cursor.oldest_ts = cursor.oldest_ts.max(newest_ts);
            cursor.scan = None;
        }
        context.checkpoint(&json!(cursor))
    }
}

fn compare_timestamps(left: &Value, right: &Value) -> Ordering {
    left["ts"]
        .as_str()
        .unwrap_or_default()
        .partial_cmp(right["ts"].as_str().unwrap_or_default())
        .unwrap_or(Ordering::Equal)
}

fn message_record(message: &Value) -> Result<InputRecord> {
    let ts = message["ts"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::new("slack_response", "Slack message is missing its timestamp"))?;
    let payload = json!({
        "ts": ts,
        "channel": message["channel"],
        "user": message["user"],
        "username": message["username"],
        "text": message["text"],
        "subtype": message["subtype"],
        "thread_ts": message["thread_ts"],
        "edited": message["edited"],
        "files": message["files"],
        "attachments": message["attachments"],
    });
    Ok(InputRecord {
        external_id: format!("{}:{}", ts, digest_json(&payload)),
        kind: Kind::Event,
        data_type: "slack.message.v1".into(),
        occurred_at: parse_slack_timestamp(ts),
        payload,
        attributes: Default::default(),
    })
}

fn parse_slack_timestamp(value: &str) -> Option<DateTime<Utc>> {
    let (seconds, micros) = value.split_once('.')?;
    let seconds = seconds.parse::<i64>().ok()?;
    let micros = micros.parse::<u32>().ok()?;
    DateTime::from_timestamp(seconds, micros.saturating_mul(1_000))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        components::LocalSourceContext,
        state::{Limits, State},
    };
    use axum::{Json, Router, extract::Query, routing::get};
    use std::{
        collections::HashMap,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering as AtomicOrdering},
        },
    };
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn resumes_partial_pages_and_restarts_expired_scans_from_the_original_boundary() {
        let expired = Arc::new(AtomicBool::new(false));
        let router = Router::new().route(
            "/",
            get(move |Query(query): Query<HashMap<String, String>>| {
                let entry = |ts| json!({"ts": ts});
                let page = |messages, next_cursor| {
                    json!({
                        "ok": true, "messages": messages,
                        "response_metadata": {"next_cursor": next_cursor},
                    })
                };
                let response = match (
                    query.get("oldest").map(String::as_str),
                    query.get("cursor").map(String::as_str),
                ) {
                    (Some("1.000001"), None) => page(
                        vec![entry("4.000001"), entry("3.000001")],
                        if expired.load(AtomicOrdering::Relaxed) {
                            "fresh"
                        } else {
                            "stale"
                        },
                    ),
                    (Some("1.000001"), Some("stale")) => {
                        expired.store(true, AtomicOrdering::Relaxed);
                        json!({"ok": false, "error": "invalid_cursor"})
                    }
                    (Some("1.000001"), Some("fresh")) => page(vec![entry("2.000001")], ""),
                    (Some("4.000001"), None) => page(vec![entry("5.000001")], ""),
                    (None, None) => page(vec![entry("5.000001"), entry("0.000001")], ""),
                    _ => panic!("Unexpected Slack query: {query:?}"),
                };
                async { Json(response) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let source = Slack {
            client: http::client().unwrap(),
            url: format!("http://{}", listener.local_addr().unwrap()),
            channel_id: "CFixture".into(),
            token: "fixture".into(),
            interval: Duration::from_secs(1),
        };
        let mock = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let directory = tempfile::tempdir().unwrap();
        let open_context = |records| {
            let state = Arc::new(
                State::open(
                    directory.path(),
                    Limits {
                        records,
                        bytes: 65536,
                    },
                )
                .unwrap(),
            );
            let context = SourceContext::local(
                CancellationToken::new(),
                false,
                LocalSourceContext {
                    state: state.clone(),
                    pipeline: "slack".into(),
                    instance: "source".into(),
                    plugin: "slack_messages".into(),
                    sinks: vec!["db".into()].into(),
                    processors: Vec::new().into(),
                },
            );
            (state, context)
        };
        let (state, context) = open_context(1);
        let original = json!({"oldest_ts": "1.000001", "page_cursor": null});
        context.checkpoint(&original).unwrap();
        let interrupt = async {
            while state.sink_status("db").unwrap().pending == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            context.cancellation().cancel();
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(source.poll(&context), interrupt)
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err().code, "stopped");
        assert_eq!(context.cursor().unwrap(), Some(original));
        drop((state, context));

        let (state, context) = open_context(10);
        source.poll(&context).await.unwrap();
        assert_eq!(state.sink_status("db").unwrap().pending, 2);
        assert_eq!(
            context.cursor().unwrap().unwrap()["scan"]["next_cursor"],
            "stale"
        );
        drop((state, context));

        let (state, context) = open_context(10);
        source.poll(&context).await.unwrap();
        assert_eq!(
            context.cursor().unwrap(),
            Some(json!({"oldest_ts": "1.000001", "scan": null}))
        );
        source.poll(&context).await.unwrap();
        source.poll(&context).await.unwrap();
        assert_eq!(
            context.cursor().unwrap(),
            Some(json!({"oldest_ts": "4.000001", "scan": null}))
        );
        source.poll(&context).await.unwrap();
        assert_eq!(context.cursor().unwrap().unwrap()["oldest_ts"], "5.000001");
        assert_eq!(state.sink_status("db").unwrap().pending, 4);

        context
            .checkpoint(&json!({"oldest_ts": "5.000001", "page_cursor": "legacy"}))
            .unwrap();
        source.poll(&context).await.unwrap();
        assert_eq!(context.cursor().unwrap().unwrap()["oldest_ts"], "5.000001");
        assert_eq!(state.sink_status("db").unwrap().pending, 5);
        mock.abort();
    }

    #[test]
    fn sorts_messages_and_versions_edits_by_payload() {
        let old = json!({"ts":"1700000000.000001","text":"old"});
        let new = json!({"ts":"1700000001.000001","text":"new"});
        let mut messages = [new.clone(), old.clone()];
        messages.sort_by(compare_timestamps);
        assert_eq!(messages[0]["ts"], "1700000000.000001");
        let edited = json!({"ts":"1700000000.000001","text":"edited"});
        assert_ne!(
            message_record(&old).unwrap().external_id,
            message_record(&edited).unwrap().external_id
        );
    }
}
