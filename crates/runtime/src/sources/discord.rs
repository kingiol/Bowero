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

struct Discord {
    client: Client,
    channel_id: String,
    token: String,
    interval: Duration,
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
    let token = crate::config::resolve_secret(&options.token)?;
    if token.is_empty() || token.contains(['\r', '\n']) {
        return Err(Error::config("Discord requires a valid bot token"));
    }
    Ok(Box::new(Discord {
        client: http::client()?,
        channel_id: options.channel_id,
        token,
        interval: Duration::from_secs(options.poll_interval_seconds),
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
        let cursor = context
            .cursor()?
            .and_then(|value| serde_json::from_value::<Cursor>(value).ok());
        let mut request = self
            .client
            .get(format!(
                "https://discord.com/api/v10/channels/{}/messages",
                self.channel_id
            ))
            .header("Authorization", format!("Bot {}", self.token))
            .query(&[("limit", "100")]);
        if let Some(last_message_id) = cursor
            .as_ref()
            .and_then(|value| value.last_message_id.as_deref())
        {
            request = request.query(&[("after", last_message_id)]);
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
        let mut messages: Vec<Value> = http::read(response, context).await?;
        messages.sort_by(compare_message_ids);
        let mut last_message_id = cursor.and_then(|value| value.last_message_id);
        for message in messages {
            let input = message_record(&message)?;
            last_message_id = Some(message["id"].as_str().unwrap_or_default().to_owned());
            let checkpoint = serde_json::json!({"last_message_id": last_message_id});
            context.accept(input, Some(&checkpoint)).await?;
        }
        if let Some(last_message_id) = last_message_id {
            context.checkpoint(&serde_json::json!({"last_message_id": last_message_id}))?;
        }
        Ok(())
    }
}

fn compare_message_ids(left: &Value, right: &Value) -> Ordering {
    let left_id = left["id"].as_str().unwrap_or_default();
    let right_id = right["id"].as_str().unwrap_or_default();
    left_id
        .len()
        .cmp(&right_id.len())
        .then_with(|| left_id.cmp(right_id))
}

fn message_record(message: &Value) -> Result<InputRecord> {
    let id = message["id"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::new("discord_response", "Discord message is missing its ID"))?;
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
