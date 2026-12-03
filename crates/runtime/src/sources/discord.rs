use super::http;
use crate::{
    ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit,
    model::digest_json,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use std::{cmp::Ordering, time::Duration};

const MESSAGE_PAGE_LIMIT: u8 = 100;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    channel_id: String,
    token: String,
    #[serde(default = "default_interval")]
    poll_interval_seconds: u64,
    #[serde(default)]
    edit_lookback_messages: u8,
}

fn default_interval() -> u64 {
    30
}

struct Discord {
    client: Client,
    url: String,
    token: String,
    interval: Duration,
    edit_lookback_messages: u8,
}

#[derive(Deserialize)]
struct Cursor {
    last_message_id: Option<String>,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    if options.channel_id.is_empty()
        || !options.channel_id.bytes().all(|byte| byte.is_ascii_digit())
        || !(1..=86_400).contains(&options.poll_interval_seconds)
    {
        return Err(Error::config(
            "Discord requires a numeric channel ID and valid interval",
        ));
    }
    if options.edit_lookback_messages > MESSAGE_PAGE_LIMIT {
        return Err(Error::config(
            "Discord edit lookback must be between 0 and 100",
        ));
    }
    let token = crate::config::resolve_secret(&options.token)?;
    if token.is_empty() || token.contains(['\r', '\n']) {
        return Err(Error::config("Discord requires a valid bot token"));
    }
    Ok(Box::new(Discord {
        client: http::client()?,
        url: format!(
            "https://discord.com/api/v10/channels/{}/messages",
            options.channel_id
        ),
        token,
        interval: Duration::from_secs(options.poll_interval_seconds),
        edit_lookback_messages: options.edit_lookback_messages,
    }))
}

#[async_trait]
impl Source for Discord {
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

impl Discord {
    async fn poll(&self, context: &SourceContext) -> Result<()> {
        let mut last_message_id = context
            .cursor()?
            .and_then(|value| serde_json::from_value::<Cursor>(value).ok())
            .and_then(|cursor| cursor.last_message_id);
        let rescan = last_message_id.is_some() && self.edit_lookback_messages > 0;
        let mut messages = self
            .fetch(context, last_message_id.as_deref(), MESSAGE_PAGE_LIMIT)
            .await?;
        messages.sort_by(compare_message_ids);
        for message in messages {
            let input = message_record(&message)?;
            let checkpoint = serde_json::json!({"last_message_id": message["id"]});
            context.accept(input, Some(&checkpoint)).await?;
            last_message_id = message["id"].as_str().map(str::to_owned);
        }
        if rescan && let Some(last_message_id) = last_message_id {
            let mut recent = self
                .fetch(context, None, self.edit_lookback_messages)
                .await?;
            recent.sort_by(compare_message_ids);
            for message in recent {
                // New arrivals belong to the forward scan, which owns the checkpoint.
                let id = discord_message_id(&message)?;
                if compare_ids(id, &last_message_id).is_le()
                    && message["edited_timestamp"].is_string()
                {
                    context.accept(message_record(&message)?, None).await?;
                }
            }
        }
        Ok(())
    }

    async fn fetch(
        &self,
        context: &SourceContext,
        after: Option<&str>,
        limit: u8,
    ) -> Result<Vec<Value>> {
        let mut request = self
            .client
            .get(&self.url)
            .header("Authorization", format!("Bot {}", self.token))
            .query(&[("limit", limit)]);
        if let Some(after) = after {
            request = request.query(&[("after", after)]);
        }
        let response = http::send(request, context).await?;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            context.report(Some("rate_limited"))?;
            context
                .wait(http::retry_after(response.headers()).unwrap_or(self.interval))
                .await;
            return Err(Error::new(
                "rate_limited",
                "Discord rate limited the request",
            ));
        }
        if response.status().is_server_error() || response.status() == StatusCode::REQUEST_TIMEOUT {
            return Err(http::unavailable());
        }
        if matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            return Err(Error::new(
                "discord_access",
                "Discord rejected the bot or channel access",
            ));
        }
        if !response.status().is_success() {
            return Err(Error::new(
                "discord_response",
                "Discord returned an unexpected response",
            ));
        }
        http::read(response, context).await
    }
}

fn compare_message_ids(left: &Value, right: &Value) -> Ordering {
    let left_id = left["id"].as_str().unwrap_or_default();
    let right_id = right["id"].as_str().unwrap_or_default();
    compare_ids(left_id, right_id)
}

fn compare_ids(left: &str, right: &str) -> Ordering {
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

fn discord_message_id(message: &Value) -> Result<&str> {
    message["id"]
        .as_str()
        .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
        .ok_or_else(|| Error::new("discord_response", "Discord message has an invalid ID"))
}

fn message_record(message: &Value) -> Result<InputRecord> {
    let id = discord_message_id(message)?;
    let payload = serde_json::json!({
        "id": id, "channel_id": message["channel_id"], "guild_id": message["guild_id"],
        "author": message["author"], "content": message["content"], "timestamp": message["timestamp"],
        "edited_timestamp": message["edited_timestamp"], "attachments": message["attachments"], "embeds": message["embeds"],
    });
    Ok(InputRecord {
        external_id: format!("{}:{}", digest_json(&id), digest_json(&payload)),
        kind: Kind::Event,
        data_type: "discord.message.v1".into(),
        occurred_at: message["timestamp"].as_str().and_then(parse_date),
        payload,
        attributes: Default::default(),
    })
}

fn parse_date(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|date| date.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        components::LocalSourceContext,
        state::{Limits, State},
    };
    use axum::{Json, Router, extract::Query, routing::get};
    use serde_json::json;
    use std::{collections::HashMap, sync::Arc};
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn rescans_edits_without_advancing_the_forward_cursor() {
        let router = Router::new().route(
            "/",
            get(|Query(query): Query<HashMap<String, String>>| async move {
                let original = json!({"id":"9","channel_id":"1","content":"old"});
                let latest = json!({"id":"10","channel_id":"1","content":"latest"});
                let edited = json!({"id":"9","channel_id":"1","content":"edited","edited_timestamp":"2026-11-30T12:01:00Z"});
                let arriving = json!({"id":"11","channel_id":"1","content":"arriving","edited_timestamp":"2026-11-30T12:02:00Z"});
                Json(match (query.get("after").map(String::as_str), query["limit"].as_str()) {
                    (None, "100") => vec![latest, original],
                    (Some("10"), "100") => vec![],
                    (None, "3") => vec![arriving, latest, edited],
                    _ => panic!("Unexpected Discord query: {query:?}"),
                })
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let mock = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let directory = tempfile::tempdir().unwrap();
        let open_context = || {
            let state = Arc::new(
                State::open(
                    directory.path(),
                    Limits {
                        records: 10,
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
                    pipeline: "discord".into(),
                    instance: "source".into(),
                    plugin: "discord".into(),
                    sinks: vec!["db".into()].into(),
                    processors: Vec::new().into(),
                },
            );
            (state, context)
        };
        let mut source = Discord {
            client: http::client().unwrap(),
            url,
            token: "test-token".into(),
            interval: Duration::from_secs(1),
            edit_lookback_messages: 0,
        };
        let (state, context) = open_context();
        source.poll(&context).await.unwrap();
        assert_eq!(
            context.cursor().unwrap(),
            Some(json!({"last_message_id":"10"}))
        );
        for _ in 0..2 {
            let delivery = state.next("db").unwrap().unwrap();
            state.settle(&delivery, None).unwrap();
        }
        source.poll(&context).await.unwrap();
        assert!(state.next("db").unwrap().is_none());
        drop((state, context));

        source.edit_lookback_messages = 3;
        let (state, context) = open_context();
        source.poll(&context).await.unwrap();
        let delivery = state.next("db").unwrap().unwrap();
        assert_eq!(delivery.record.payload["content"], "edited");
        state.settle(&delivery, None).unwrap();
        assert!(state.next("db").unwrap().is_none());
        assert_eq!(
            context.cursor().unwrap(),
            Some(json!({"last_message_id":"10"}))
        );
        drop((state, context));

        let (state, context) = open_context();
        source.poll(&context).await.unwrap();
        assert!(state.next("db").unwrap().is_none());
        mock.abort();
    }

    #[test]
    fn sorts_messages_and_versions_edits_by_payload() {
        let first = serde_json::json!({"id":"9","channel_id":"1","content":"old","timestamp":"2026-11-30T12:00:00Z"});
        let second = serde_json::json!({"id":"10","channel_id":"1","content":"new","timestamp":"2026-11-30T12:01:00Z"});
        let mut messages = [second.clone(), first.clone()];
        messages.sort_by(compare_message_ids);
        assert_eq!(messages[0]["id"], "9");
        let edited = serde_json::json!({"id":"9","channel_id":"1","content":"edited","timestamp":"2026-11-30T12:00:00Z"});
        assert_ne!(
            message_record(&first).unwrap().external_id,
            message_record(&edited).unwrap().external_id
        );
    }
}
