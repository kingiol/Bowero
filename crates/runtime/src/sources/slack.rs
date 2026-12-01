use super::http;
use crate::model::digest_json;
use crate::{ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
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
    channel_id: String,
    token: String,
    interval: Duration,
}

#[derive(Default, Deserialize)]
struct Cursor {
    oldest_ts: Option<String>,
    page_cursor: Option<String>,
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
        let cursor = context
            .cursor()?
            .and_then(|value| serde_json::from_value::<Cursor>(value).ok())
            .unwrap_or_default();
        let mut request = self
            .client
            .get("https://slack.com/api/conversations.history")
            .bearer_auth(&self.token)
            .query(&[("channel", self.channel_id.as_str()), ("limit", "200")]);
        if let Some(oldest_ts) = cursor.oldest_ts.as_deref() {
            request = request.query(&[("oldest", oldest_ts)]);
        }
        if let Some(page_cursor) = cursor.page_cursor.as_deref() {
            request = request.query(&[("cursor", page_cursor)]);
        }
        let response = http::send(request, context).await?;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            context.report(Some("rate_limited"))?;
            context
                .wait(http::retry_after(response.headers()).unwrap_or(self.interval))
                .await;
            return Ok(());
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
            return Err(Error::new(
                "slack_access",
                history
                    .error
                    .as_deref()
                    .unwrap_or("Slack rejected the channel request"),
            ));
        }
        let mut messages = history.messages;
        messages.sort_by(compare_timestamps);
        let mut oldest_ts = cursor.oldest_ts;
        let page_cursor = history.response_metadata.next_cursor.clone();
        for message in messages {
            let input = message_record(&message)?;
            oldest_ts = message["ts"].as_str().map(ToOwned::to_owned).or(oldest_ts);
            let checkpoint = json!({
                "oldest_ts": oldest_ts,
                "page_cursor": page_cursor,
            });
            context.accept(input, Some(&checkpoint)).await?;
        }
        let next_cursor = history
            .response_metadata
            .next_cursor
            .filter(|cursor| !cursor.is_empty());
        context.checkpoint(&json!({"oldest_ts": oldest_ts, "page_cursor": next_cursor}))?;
        Ok(())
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
