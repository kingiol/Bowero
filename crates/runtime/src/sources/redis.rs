use crate::model::digest_json;
use crate::{ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit};
use async_trait::async_trait;
use base64::Engine;
use redis::{
    AsyncCommands, RedisError, Value,
    streams::{StreamId, StreamReadOptions, StreamReadReply},
};
use serde::Deserialize;
use serde_json::{Map, Value as JsonValue, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    url: String,
    stream: String,
    group: String,
    consumer: String,
    #[serde(default = "default_count")]
    count: usize,
    #[serde(default = "default_block_ms")]
    block_ms: usize,
}

fn default_count() -> usize {
    100
}

fn default_block_ms() -> usize {
    5_000
}

struct RedisStreams {
    client: redis::Client,
    stream: String,
    group: String,
    consumer: String,
    count: usize,
    block_ms: usize,
    initialized: bool,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    if options.stream.is_empty()
        || options.group.is_empty()
        || options.consumer.is_empty()
        || !(1..=10_000).contains(&options.count)
        || !(1..=300_000).contains(&options.block_ms)
    {
        return Err(Error::config(
            "Redis Streams requires non-empty names and valid count and block_ms",
        ));
    }
    let url = crate::config::resolve_secret(&options.url)?;
    let client = redis::Client::open(url).map_err(redis_config_error)?;
    Ok(Box::new(RedisStreams {
        client,
        stream: options.stream,
        group: options.group,
        consumer: options.consumer,
        count: options.count,
        block_ms: options.block_ms,
        initialized: false,
    }))
}

fn redis_config_error(_: RedisError) -> Error {
    Error::config("Invalid Redis connection settings")
}

fn redis_connection_error(_: RedisError) -> Error {
    Error::new("upstream_unavailable", "Redis connection is unavailable")
}

fn redis_error(error: RedisError) -> Error {
    match error.kind() {
        redis::ErrorKind::AuthenticationFailed | redis::ErrorKind::ResponseError => {
            Error::new("redis_access", "Redis rejected the request")
        }
        redis::ErrorKind::IoError | redis::ErrorKind::ClusterConnectionNotFound => {
            Error::new("upstream_unavailable", "Redis connection is unavailable")
        }
        _ => Error::new("redis_stream", "Redis Streams operation failed"),
    }
}

#[async_trait]
impl Source for RedisStreams {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        let mut connection = self
            .client
            .get_multiplexed_async_connection()
            .await
            .map_err(redis_connection_error)?;
        self.ensure_group(&mut connection).await?;
        while !context.cancellation().is_cancelled() {
            context.wait_for_capacity().await?;
            let processed = self.read_pending(&mut connection, context).await?;
            if processed == 0 {
                self.read_new(&mut connection, context).await?;
            }
        }
        Ok(SourceExit::Stopped)
    }
}

impl RedisStreams {
    async fn ensure_group(
        &mut self,
        connection: &mut redis::aio::MultiplexedConnection,
    ) -> Result<()> {
        if self.initialized {
            return Ok(());
        }
        match connection
            .xgroup_create_mkstream(&self.stream, &self.group, "$")
            .await
        {
            Ok(()) => {}
            Err(error) if error.to_string().contains("BUSYGROUP") => {}
            Err(error) => return Err(redis_error(error)),
        }
        self.initialized = true;
        Ok(())
    }

    async fn read_pending(
        &mut self,
        connection: &mut redis::aio::MultiplexedConnection,
        context: &SourceContext,
    ) -> Result<usize> {
        let options = StreamReadOptions::default()
            .group(&self.group, &self.consumer)
            .count(self.count);
        let reply = connection
            .xread_options(&[self.stream.as_str()], &["0"], &options)
            .await
            .map_err(redis_error)?;
        self.accept_reply(connection, reply, context).await
    }

    async fn read_new(
        &mut self,
        connection: &mut redis::aio::MultiplexedConnection,
        context: &SourceContext,
    ) -> Result<usize> {
        let options = StreamReadOptions::default()
            .group(&self.group, &self.consumer)
            .count(self.count)
            .block(self.block_ms);
        let reply = connection
            .xread_options(&[self.stream.as_str()], &[">"], &options)
            .await
            .map_err(redis_error)?;
        self.accept_reply(connection, reply, context).await
    }

    async fn accept_reply(
        &mut self,
        connection: &mut redis::aio::MultiplexedConnection,
        reply: Option<StreamReadReply>,
        context: &SourceContext,
    ) -> Result<usize> {
        let Some(reply) = reply else {
            context.report(None)?;
            return Ok(0);
        };
        let mut accepted = 0;
        for stream in reply.keys {
            for entry in stream.ids {
                let record = record(&self.stream, &entry)?;
                context.accept(record, None).await?;
                let _: usize = connection
                    .xack(&self.stream, &self.group, &[entry.id.as_str()])
                    .await
                    .map_err(redis_error)?;
                accepted += 1;
            }
        }
        context.report(None)?;
        Ok(accepted)
    }
}

fn record(stream: &str, entry: &StreamId) -> Result<InputRecord> {
    let fields = entry
        .map
        .iter()
        .map(|(key, value)| (key.clone(), redis_value(value)))
        .collect::<Map<_, _>>();
    let payload = json!({"stream": stream, "id": entry.id, "fields": fields});
    Ok(InputRecord {
        external_id: format!("{}:{}", entry.id, digest_json(&payload)),
        kind: Kind::Event,
        data_type: "redis.stream.v1".into(),
        occurred_at: None,
        payload,
        attributes: Default::default(),
    })
}

fn redis_value(value: &Value) -> JsonValue {
    match value {
        Value::Nil => JsonValue::Null,
        Value::Int(number) => json!(number),
        Value::BulkString(bytes) => match String::from_utf8(bytes.clone()) {
            Ok(text) => JsonValue::String(text),
            Err(_) => json!({"base64": base64::engine::general_purpose::STANDARD.encode(bytes)}),
        },
        Value::Array(values) => JsonValue::Array(values.iter().map(redis_value).collect()),
        Value::SimpleString(text) => JsonValue::String(text.clone()),
        Value::Okay => json!(true),
        Value::Map(values) => JsonValue::Object(
            values
                .iter()
                .filter_map(|(key, value)| redis_key(key).map(|key| (key, redis_value(value))))
                .collect(),
        ),
        Value::Attribute { data, .. } => redis_value(data),
        Value::Set(values) => JsonValue::Array(values.iter().map(redis_value).collect()),
        Value::Double(number) => json!(number),
        Value::Boolean(value) => json!(value),
        Value::BigNumber(value) => json!(value.to_string()),
        Value::VerbatimString { text, .. } => JsonValue::String(text.clone()),
        Value::Push { data, .. } => JsonValue::Array(data.iter().map(redis_value).collect()),
        Value::ServerError(_) => JsonValue::String("server_error".into()),
    }
}

fn redis_key(value: &Value) -> Option<String> {
    match value {
        Value::BulkString(bytes) => String::from_utf8(bytes.clone()).ok(),
        Value::SimpleString(text) => Some(text.clone()),
        Value::Int(number) => Some(number.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use redis::streams::StreamId;
    use std::collections::HashMap;

    #[test]
    fn converts_stream_entry_to_versioned_event() {
        let entry = StreamId {
            id: "1700000000000-0".into(),
            map: HashMap::from([("title".into(), Value::BulkString(b"hello".to_vec()))]),
        };
        let record = record("events", &entry).unwrap();
        assert_eq!(record.kind, Kind::Event);
        assert_eq!(record.data_type, "redis.stream.v1");
        assert!(record.external_id.starts_with("1700000000000-0:"));
    }
}
