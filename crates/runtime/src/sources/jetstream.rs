use super::http;
use crate::{ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit};
use async_nats::{
    ConnectOptions, ServerAddr,
    jetstream::{
        self,
        consumer::{AckPolicy, PullConsumer},
    },
};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::DateTime;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    url: String,
    stream: String,
    consumer: String,
    credentials_file: Option<PathBuf>,
}

struct JetStream {
    address: ServerAddr,
    stream: String,
    consumer: String,
    credentials: Option<PathBuf>,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    let valid = |value: &str| {
        !value.is_empty()
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    };
    let address: ServerAddr = options
        .url
        .parse()
        .map_err(|_| Error::config("Invalid NATS server address"))?;
    if !valid(&options.stream) || !valid(&options.consumer) {
        return Err(Error::config(
            "NATS requires a stream and a durable consumer name",
        ));
    }
    let credentials = options
        .credentials_file
        .map(|path| config.path(path))
        .transpose()?;
    if credentials.as_ref().is_some_and(|path| !path.is_file()) {
        return Err(Error::config("Cannot read NATS credentials file"));
    }
    Ok(Box::new(JetStream {
        address,
        stream: options.stream,
        consumer: options.consumer,
        credentials,
    }))
}

#[async_trait]
impl Source for JetStream {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        let options = ConnectOptions::new().connection_timeout(Duration::from_secs(8));
        let options = if let Some(path) = &self.credentials {
            options
                .credentials_file(path)
                .await
                .map_err(|_| Error::config("Invalid NATS credentials file"))?
        } else {
            options
        };
        let client = tokio::select! {
            _ = context.cancellation().cancelled() => return Ok(SourceExit::Stopped),
            result = options.connect(self.address.clone()) => result.map_err(|_| http::unavailable())?,
        };
        let js = jetstream::new(client);
        let consumer: PullConsumer = tokio::select! {
            _ = context.cancellation().cancelled() => return Ok(SourceExit::Stopped),
            result = js.get_consumer_from_stream(&self.consumer, &self.stream) => {
                result.map_err(|_| Error::new("nats_consumer", "Could not open the configured JetStream consumer"))?
            },
        };
        let config = &consumer.cached_info().config;
        if config.ack_policy != AckPolicy::Explicit
            || config.durable_name.as_deref() != Some(&self.consumer)
        {
            return Err(Error::config(
                "JetStream consumer must be durable and use explicit ACK",
            ));
        }
        context.report(None)?;
        while !context.cancellation().is_cancelled() {
            context.wait_for_capacity().await?;
            let mut batch = tokio::select! {
                _ = context.cancellation().cancelled() => return Ok(SourceExit::Stopped),
                result = consumer.batch().max_messages(1).expires(Duration::from_secs(2)).messages() => {
                    result.map_err(|_| http::unavailable())?
                },
            };
            let next = tokio::select! {
                _ = context.cancellation().cancelled() => return Ok(SourceExit::Stopped),
                next = batch.next() => next,
            };
            let Some(message) = next else {
                continue;
            };
            let message = message.map_err(|_| http::unavailable())?;
            let info = message.info().map_err(|_| {
                Error::new("upstream_response", "JetStream message is missing metadata")
            })?;
            let payload = serde_json::from_slice::<Value>(&message.payload).unwrap_or_else(|_| {
                match std::str::from_utf8(&message.payload) {
                    Ok(text) => Value::String(text.to_owned()),
                    Err(_) => json!({"encoding":"base64","data":STANDARD.encode(&message.payload)}),
                }
            });
            let input = InputRecord {
                external_id: info.stream_sequence.to_string(),
                kind: Kind::Event,
                data_type: "nats.message.v1".into(),
                occurred_at: DateTime::from_timestamp(
                    info.published.unix_timestamp(),
                    info.published.nanosecond(),
                ),
                payload,
                attributes: BTreeMap::from([("subject".into(), json!(message.subject.as_str()))]),
            };
            context.accept(input, None).await?;
            tokio::select! {
                _ = context.cancellation().cancelled() => return Ok(SourceExit::Stopped),
                result = message.double_ack() => result.map_err(|_| http::unavailable())?,
            }
        }
        Ok(SourceExit::Stopped)
    }
}
