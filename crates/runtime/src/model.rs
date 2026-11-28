use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn config(message: impl Into<String>) -> Self {
        Self::new("invalid_config", message)
    }

    pub(crate) fn state(_: impl fmt::Display) -> Self {
        Self::new("state_io", "Could not read or write the runtime state")
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Event,
    Resource,
    Snapshot,
    Change,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InputRecord {
    pub external_id: String,
    pub kind: Kind,
    pub data_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurred_at: Option<DateTime<Utc>>,
    pub payload: Value,
    #[serde(default)]
    pub attributes: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SourceRef {
    pub plugin: String,
    pub instance_id: String,
    pub external_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DataRecord {
    pub version: u32,
    pub id: String,
    pub pipeline_id: String,
    pub source: SourceRef,
    pub kind: Kind,
    pub data_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occurred_at: Option<DateTime<Utc>>,
    pub ingested_at: DateTime<Utc>,
    pub payload: Value,
    pub attributes: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<Value>,
}

impl DataRecord {
    pub(crate) fn from_input(
        pipeline: &str,
        instance: &str,
        plugin: &str,
        input: InputRecord,
    ) -> Self {
        let id = digest_json(&[pipeline, instance, &input.external_id]);
        Self {
            version: 1,
            id,
            pipeline_id: pipeline.into(),
            source: SourceRef {
                plugin: plugin.into(),
                instance_id: instance.into(),
                external_id: input.external_id,
            },
            kind: input.kind,
            data_type: input.data_type,
            occurred_at: input.occurred_at,
            ingested_at: Utc::now(),
            payload: input.payload,
            attributes: input.attributes,
            raw: None,
        }
    }
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

// Keep object ordering independent of serde_json features enabled by the host application.
pub(crate) fn digest_json<T: Serialize>(value: &T) -> String {
    fn canonical(value: Value) -> Value {
        match value {
            Value::Object(map) => {
                let ordered: BTreeMap<_, _> =
                    map.into_iter().map(|(k, v)| (k, canonical(v))).collect();
                Value::Object(ordered.into_iter().collect())
            }
            Value::Array(items) => Value::Array(items.into_iter().map(canonical).collect()),
            other => other,
        }
    }
    let value = serde_json::to_value(value).expect("serializable Bowero value");
    digest(&serde_json::to_vec(&canonical(value)).expect("serializable Bowero JSON"))
}
