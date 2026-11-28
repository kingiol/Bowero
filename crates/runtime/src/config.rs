use crate::{Error, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pipeline {
    pub version: u32,
    pub id: String,
    pub sources: BTreeMap<String, Spec>,
    pub sinks: BTreeMap<String, Spec>,
    #[serde(default)]
    pub processors: Vec<Spec>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Spec {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(flatten)]
    pub options: BTreeMap<String, Value>,
}

impl Spec {
    pub fn parse<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_value(serde_json::to_value(&self.options).expect("JSON fields"))
            .map_err(|_| Error::config(format!("Invalid fields for component type {}", self.kind)))
    }
}

pub(crate) fn read_pipeline(path: &Path) -> Result<(Pipeline, PathBuf)> {
    let absolute = path
        .canonicalize()
        .map_err(|_| Error::config("Cannot open Pipeline file"))?;
    let input = fs::read(&absolute).map_err(|_| Error::config("Cannot read Pipeline file"))?;
    let pipeline: Pipeline = serde_yaml_ng::from_slice(&input).map_err(|err| {
        let line = err.location().map_or(0, |location| location.line());
        Error::config(format!("Invalid Pipeline YAML near line {line}"))
    })?;
    if pipeline.version != 1 {
        return Err(Error::config("Unsupported Pipeline version"));
    }
    if !valid_name(&pipeline.id)
        || pipeline.sources.is_empty()
        || pipeline.sinks.is_empty()
        || pipeline
            .sources
            .keys()
            .chain(pipeline.sinks.keys())
            .any(|name| !valid_name(name))
    {
        return Err(Error::config(
            "Expected a valid Pipeline ID and named sources and sinks",
        ));
    }
    Ok((
        pipeline,
        absolute
            .parent()
            .expect("absolute config parent")
            .to_path_buf(),
    ))
}

fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

pub(crate) fn secret_name(value: &str) -> Result<&str> {
    if let Some(name) = value
        .strip_prefix("${secret:")
        .and_then(|s| s.strip_suffix('}'))
    {
        if !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            return Ok(name);
        }
        return Err(Error::config("Invalid credential reference"));
    }
    Err(Error::config("Expected a credential reference"))
}

pub(crate) fn resolve_secret(value: &str) -> Result<String> {
    let name = secret_name(value)?;
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::config(format!("Missing credential {name}")))
}

// Resolve existing symlinks before checking aliases, even for not-yet-created output files.
pub(crate) fn resolved_path(path: &Path) -> Result<PathBuf> {
    if let Ok(path) = path.canonicalize() {
        return Ok(path);
    }
    if path.symlink_metadata().is_ok_and(|meta| meta.is_symlink()) {
        return Err(Error::config("Local path points to an unavailable target"));
    }
    let name = path
        .file_name()
        .ok_or_else(|| Error::config("Invalid local path"))?;
    let parent = path
        .parent()
        .ok_or_else(|| Error::config("Invalid local path"))?;
    Ok(resolved_path(parent)?.join(name))
}
