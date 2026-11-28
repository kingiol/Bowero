use crate::model::{digest, digest_json};
use crate::{
    ComponentConfig, DataRecord, Error, InputRecord, Result, Sink, SinkFailure, Source,
    SourceContext, SourceExit,
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap, io, os::unix::ffi::OsStrExt, path::PathBuf, process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
};

const MAX_FRAME: usize = 4 * 1024 * 1024;
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    manifest: PathBuf,
    #[serde(default = "empty_config")]
    config: Value,
}

fn empty_config() -> Value {
    json!({})
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum FieldType {
    String,
    Integer,
    Boolean,
    Object,
    Array,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Field {
    #[serde(rename = "type")]
    kind: FieldType,
    #[serde(default)]
    required: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    #[serde(rename = "type")]
    component_type: String,
    version: String,
    role: String,
    protocol_version: u32,
    entry: PathBuf,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    config_fields: BTreeMap<String, Field>,
    #[serde(default)]
    secrets: Vec<String>,
    #[serde(default)]
    finite: bool,
}

struct Plugin {
    manifest: Manifest,
    config: Value,
    entry: PathBuf,
    root: PathBuf,
    binding_key: String,
}

impl Plugin {
    fn load(config: &ComponentConfig, role: &str) -> Result<Self> {
        let options: Options = config.options()?;
        let path = config.path(options.manifest)?;
        let bytes =
            std::fs::read(&path).map_err(|_| Error::config("Cannot read plugin manifest"))?;
        let manifest: Manifest = serde_yaml_ng::from_slice(&bytes)
            .map_err(|_| Error::config("Invalid plugin manifest"))?;
        if manifest.role != role
            || manifest.protocol_version != 1
            || manifest.version.is_empty()
            || manifest.component_type.is_empty()
            || manifest.component_type.len() > 128
        {
            return Err(Error::config("Incompatible plugin manifest"));
        }
        let fields = options
            .config
            .as_object()
            .ok_or_else(|| Error::config("Plugin config must be an object"))?;
        if fields
            .keys()
            .any(|k| !manifest.config_fields.contains_key(k))
        {
            return Err(Error::config("Unknown plugin configuration field"));
        }
        for (name, field) in &manifest.config_fields {
            let valid = match fields.get(name) {
                None => !field.required,
                Some(value) => match field.kind {
                    FieldType::String => value.is_string(),
                    FieldType::Integer => value.is_i64() || value.is_u64(),
                    FieldType::Boolean => value.is_boolean(),
                    FieldType::Object => value.is_object(),
                    FieldType::Array => value.is_array(),
                },
            };
            if !valid {
                return Err(Error::config(
                    "Missing or invalid plugin configuration field",
                ));
            }
        }
        for name in &manifest.secrets {
            if name == "BOWERO_CONTROL_TOKEN" || name == "PATH" {
                return Err(Error::config(
                    "Plugin manifest requests a reserved environment variable",
                ));
            }
            crate::config::resolve_secret(&format!("${{secret:{name}}}"))?;
        }
        let root = path.parent().expect("manifest parent").to_path_buf();
        let entry = root
            .join(&manifest.entry)
            .canonicalize()
            .map_err(|_| Error::config("Plugin executable does not exist"))?;
        if !entry.is_file() {
            return Err(Error::config("Plugin executable must be a regular file"));
        }
        let binding_key = digest_json(&(
            digest(path.as_os_str().as_bytes()),
            digest(entry.as_os_str().as_bytes()),
            &manifest,
        ));
        Ok(Self {
            manifest,
            config: options.config,
            entry,
            root,
            binding_key,
        })
    }

    async fn connect(&self) -> Result<Rpc> {
        let mut command = Command::new(&self.entry);
        command
            .args(&self.manifest.args)
            .current_dir(&self.root)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        for name in &self.manifest.secrets {
            command.env(
                name,
                crate::config::resolve_secret(&format!("${{secret:{name}}}"))?,
            );
        }
        let mut child = command
            .spawn()
            .map_err(|_| plugin_error("plugin_exit", "Could not launch plugin"))?;
        let input = child.stdin.take().expect("piped plugin stdin");
        let output = BufReader::new(child.stdout.take().expect("piped plugin stdout"));
        let mut rpc = Rpc {
            child,
            input,
            output,
            next: 0,
        };
        let response = rpc
            .call(
                "initialize",
                json!({
                    "protocol_version": 1, "role": self.manifest.role, "config": self.config
                }),
            )
            .await?;
        if response["protocol_version"] != 1
            || response["role"] != self.manifest.role
            || response["name"].as_str().is_none_or(str::is_empty)
        {
            return Err(plugin_error(
                "plugin_incompatible",
                "Plugin returned incompatible initialization metadata",
            ));
        }
        Ok(rpc)
    }
}

struct Rpc {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl Rpc {
    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next += 1;
        let mut request = serde_json::to_vec(&json!({
            "jsonrpc":"2.0", "id":self.next, "method":method, "params":params
        }))
        .expect("serializable plugin request");
        if request.len() > MAX_FRAME {
            return Err(plugin_error(
                "plugin_protocol",
                "Plugin request exceeds the frame limit",
            ));
        }
        request.push(b'\n');
        let response = tokio::time::timeout(CALL_TIMEOUT, async {
            self.input.write_all(&request).await.map_err(plugin_io)?;
            self.input.flush().await.map_err(plugin_io)?;
            let bytes = read_line(&mut self.output, MAX_FRAME)
                .await
                .map_err(plugin_io)?
                .ok_or_else(|| plugin_error("plugin_exit", "Plugin closed its protocol stream"))?;
            let reply: Value = serde_json::from_slice(&bytes)
                .map_err(|_| plugin_error("plugin_protocol", "Plugin returned invalid JSON"))?;
            if reply["jsonrpc"] != "2.0" || reply["id"] != self.next || reply.get("error").is_some()
            {
                return Err(plugin_error(
                    "plugin_protocol",
                    "Plugin returned an invalid response",
                ));
            }
            reply.get("result").cloned().ok_or_else(|| {
                plugin_error("plugin_protocol", "Plugin response is missing a result")
            })
        })
        .await;
        response.unwrap_or_else(|_| Err(plugin_error("plugin_timeout", "Plugin request timed out")))
    }

    async fn close(mut self) {
        let _ = self.call("shutdown", json!({})).await;
        let _ = self.child.kill().await;
    }
}

fn plugin_error(code: &'static str, message: &'static str) -> Error {
    Error::new(code, message)
}

fn plugin_io(err: io::Error) -> Error {
    if err.kind() == io::ErrorKind::InvalidData {
        plugin_error("plugin_protocol", "Plugin response exceeds the frame limit")
    } else {
        plugin_error("plugin_exit", "Plugin transport closed")
    }
}

pub(crate) async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max: usize,
) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    loop {
        let buffer = reader.fill_buf().await?;
        if buffer.is_empty() {
            return Ok((!line.is_empty()).then_some(line));
        }
        let newline = buffer.iter().position(|&byte| byte == b'\n');
        let n = newline.unwrap_or(buffer.len());
        if line.len() + n > max {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Line exceeds the size limit",
            ));
        }
        line.extend_from_slice(&buffer[..n]);
        reader.consume(n + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(Some(line));
        }
    }
}

struct ExternalSource(Plugin);

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum SourceResult {
    Record { record: InputRecord, cursor: Value },
    Idle,
    Eof,
}

#[async_trait]
impl Source for ExternalSource {
    fn binding_key(&self) -> Option<&str> {
        Some(&self.0.binding_key)
    }

    fn finite(&self) -> bool {
        self.0.manifest.finite
    }

    fn component_type(&self) -> Option<&str> {
        Some(&self.0.manifest.component_type)
    }

    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        let mut rpc = self.0.connect().await?;
        let outcome = self.consume(&mut rpc, context).await;
        if outcome.is_ok() {
            rpc.close().await;
        }
        outcome
    }
}

impl ExternalSource {
    async fn consume(&self, rpc: &mut Rpc, context: &SourceContext) -> Result<SourceExit> {
        let mut cursor = context.cursor()?.unwrap_or(Value::Null);
        loop {
            let response = tokio::select! {
                _ = context.cancellation().cancelled() => return Ok(SourceExit::Stopped),
                response = rpc.call("source.next", json!({"cursor":cursor})) => response?,
            };
            let response: SourceResult = serde_json::from_value(response).map_err(|_| {
                plugin_error(
                    "plugin_protocol",
                    "Plugin returned an invalid source result",
                )
            })?;
            match response {
                SourceResult::Record {
                    record,
                    cursor: next,
                } => {
                    if next.is_null() || next == cursor {
                        return Err(plugin_error(
                            "plugin_protocol",
                            "Plugin source cursor did not advance",
                        ));
                    }
                    context.accept(record, Some(&next)).await?;
                    cursor = next;
                }
                SourceResult::Idle => context.wait(Duration::from_millis(100)).await,
                SourceResult::Eof => return Ok(SourceExit::Finished),
            }
        }
    }
}

struct ExternalSink {
    plugin: Plugin,
    rpc: Option<Rpc>,
}

#[async_trait]
impl Sink for ExternalSink {
    fn binding_key(&self) -> Option<&str> {
        Some(&self.plugin.binding_key)
    }

    async fn write(
        &mut self,
        record: &DataRecord,
        delivery_id: &str,
    ) -> std::result::Result<(), SinkFailure> {
        if self.rpc.is_none() {
            self.rpc = Some(self.plugin.connect().await.map_err(plugin_failure)?);
        }
        let result = self
            .rpc
            .as_mut()
            .expect("plugin connected")
            .call(
                "sink.write",
                json!({"record":record, "delivery_id":delivery_id}),
            )
            .await;
        match result {
            Ok(value) => match value["status"].as_str() {
                Some("committed") => Ok(()),
                Some("retryable_error") => Err(SinkFailure {
                    code: "plugin_retryable",
                    retryable: true,
                }),
                Some("permanent_error") => Err(SinkFailure {
                    code: "plugin_permanent",
                    retryable: false,
                }),
                _ => {
                    self.rpc = None;
                    Err(SinkFailure {
                        code: "plugin_protocol",
                        retryable: true,
                    })
                }
            },
            Err(error) => {
                self.rpc = None;
                Err(plugin_failure(error))
            }
        }
    }

    async fn close(&mut self) {
        if let Some(rpc) = self.rpc.take() {
            rpc.close().await;
        }
    }
}

fn plugin_failure(error: Error) -> SinkFailure {
    SinkFailure {
        code: error.code,
        retryable: error.code != "plugin_incompatible",
    }
}

pub(crate) fn source(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    Ok(Box::new(ExternalSource(Plugin::load(config, "source")?)))
}

pub(crate) fn sink(config: &ComponentConfig) -> Result<Box<dyn Sink>> {
    Ok(Box::new(ExternalSink {
        plugin: Plugin::load(config, "sink")?,
        rpc: None,
    }))
}
