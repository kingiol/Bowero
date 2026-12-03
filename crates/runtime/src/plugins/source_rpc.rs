use super::{CALL_TIMEOUT, MAX_FRAME, Rpc, plugin_error, plugin_io, read_line};
use crate::{Error, InputRecord, Result, SourceContext, SourceExit, config::Spec, sources};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    sync::{Arc, Mutex, mpsc},
};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

fn protocol_error() -> Error {
    plugin_error("plugin_protocol", "Invalid Source plugin protocol message")
}

pub(super) fn known_code(code: &str) -> &'static str {
    match code {
        "capacity_reached" => "capacity_reached",
        "delivery_failed" => "delivery_failed",
        "discord_access" => "discord_access",
        "discord_response" => "discord_response",
        "github_access" => "github_access",
        "gitlab_access" => "gitlab_access",
        "gitlab_response" => "gitlab_response",
        "gmail_account_mismatch" => "gmail_account_mismatch",
        "gmail_auth_required" => "gmail_auth_required",
        "gmail_resync_required" => "gmail_resync_required",
        "google_calendar_auth_required" => "google_calendar_auth_required",
        "google_calendar_resync_required" => "google_calendar_resync_required",
        "http_json_response" => "http_json_response",
        "imap_access" => "imap_access",
        "imap_auth" => "imap_auth",
        "imap_response" => "imap_response",
        "identity_conflict" => "identity_conflict",
        "input_changed" => "input_changed",
        "input_io" => "input_io",
        "invalid_config" => "invalid_config",
        "invalid_jsonl" => "invalid_jsonl",
        "invalid_record" => "invalid_record",
        "nats_consumer" => "nats_consumer",
        "mysql_access" => "mysql_access",
        "mysql_snapshot" => "mysql_snapshot",
        "plugin_exit" => "plugin_exit",
        "plugin_protocol" => "plugin_protocol",
        "postgres_access" => "postgres_access",
        "postgres_snapshot" => "postgres_snapshot",
        "redis_access" => "redis_access",
        "redis_stream" => "redis_stream",
        "slack_access" => "slack_access",
        "slack_response" => "slack_response",
        "rate_limited" => "rate_limited",
        "record_too_large" => "record_too_large",
        "s3_access" => "s3_access",
        "s3_list" => "s3_list",
        "s3_object" => "s3_object",
        "state_io" => "state_io",
        "stopped" => "stopped",
        "telegram_access" => "telegram_access",
        "upstream_response" => "upstream_response",
        "upstream_unavailable" => "upstream_unavailable",
        "webhook_listen" => "webhook_listen",
        _ => "source_rejected",
    }
}

fn frame(value: Value) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(&value).expect("serializable Source plugin message");
    if bytes.len() > MAX_FRAME {
        return Err(protocol_error());
    }
    bytes.push(b'\n');
    Ok(bytes)
}

fn response(id: u64, result: Result<impl Serialize>) -> Value {
    match result {
        Ok(value) => json!({"jsonrpc":"2.0", "id":id, "result":value}),
        Err(error) => json!({
            "jsonrpc":"2.0", "id":id,
            "error":{"code":-32000, "message":"Source operation failed", "data":error.code}
        }),
    }
}

fn parse(payload: &[u8]) -> Result<Value> {
    let value: Value = serde_json::from_slice(payload).map_err(|_| protocol_error())?;
    if value["jsonrpc"] != "2.0" {
        return Err(protocol_error());
    }
    Ok(value)
}

fn callback(method: &str, params: Value, context: &SourceContext) -> Result<Value> {
    match method {
        "source.cursor" => context.cursor().map(|cursor| json!(cursor)),
        "source.checkpoint" => context.checkpoint(&params).map(|()| Value::Null),
        "source.report" => {
            let code: Option<String> =
                serde_json::from_value(params).map_err(|_| protocol_error())?;
            context
                .report(code.as_deref().map(known_code))
                .map(|()| Value::Null)
        }
        "source.capacity" => context.has_capacity().map(|capacity| json!(capacity)),
        "source.pending" => context.has_pending().map(|pending| json!(pending)),
        "source.accept" => {
            #[derive(serde::Deserialize)]
            struct Submission {
                record: InputRecord,
                cursor: Option<Value>,
            }
            let Submission { record, cursor } =
                serde_json::from_value(params).map_err(|_| protocol_error())?;
            context
                .try_accept(record, cursor.as_ref())
                .map(|()| Value::Null)
        }
        _ => Err(protocol_error()),
    }
}

pub(super) async fn consume(rpc: &mut Rpc, context: &SourceContext) -> Result<SourceExit> {
    loop {
        let bytes = tokio::select! {
            biased;
            _ = context.cancellation().cancelled() => return Ok(SourceExit::Stopped),
            bytes = read_line(&mut rpc.output, MAX_FRAME) => bytes.map_err(plugin_io)?,
        }
        .ok_or_else(|| plugin_error("plugin_exit", "Source plugin closed its stream"))?;
        let mut request = parse(&bytes)?;
        if request["method"] == "source.finished" && request.get("id").is_none() {
            return match request["params"]["exit"].as_str() {
                Some("finished") => Ok(SourceExit::Finished),
                Some("stopped") => Ok(SourceExit::Stopped),
                _ => Err(plugin_error(
                    known_code(
                        request["params"]["error"]
                            .as_str()
                            .ok_or_else(protocol_error)?,
                    ),
                    "Source plugin stopped with an error",
                )),
            };
        }
        let id = request["id"].as_u64().ok_or_else(protocol_error)?;
        let params = request["params"].take();
        let method = request["method"].as_str().ok_or_else(protocol_error)?;
        let reply = frame(response(id, callback(method, params, context)))?;
        tokio::time::timeout(CALL_TIMEOUT, rpc.input.write_all(&reply))
            .await
            .map_err(|_| plugin_error("plugin_timeout", "Source plugin did not read its response"))?
            .map_err(plugin_io)?;
    }
}

pub(crate) struct SourceConnection(Mutex<Connection>);

struct Connection {
    replies: mpsc::Receiver<Value>,
    output: io::Stdout,
    next: u64,
}

fn read(input: &mut BufReader<io::Stdin>) -> Result<Value> {
    let mut bytes = Vec::new();
    input
        .take(MAX_FRAME as u64 + 1)
        .read_until(b'\n', &mut bytes)
        .map_err(plugin_io)?;
    if bytes.is_empty() {
        return Err(host_closed());
    }
    if bytes.pop() != Some(b'\n') || bytes.len() > MAX_FRAME {
        return Err(protocol_error());
    }
    parse(&bytes)
}

fn host_closed() -> Error {
    plugin_error("plugin_exit", "Runtime closed its protocol stream")
}

fn send(output: &mut io::Stdout, packet: Value) -> Result<()> {
    output.write_all(&frame(packet)?).map_err(plugin_io)?;
    output.flush().map_err(plugin_io)
}

impl SourceConnection {
    pub(crate) fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        // Official runners use a multi-thread runtime, so each synchronous context method can wait for the host.
        tokio::task::block_in_place(|| {
            let mut connection = self.0.lock().map_err(Error::state)?;
            connection.next += 1;
            let id = connection.next;
            send(
                &mut connection.output,
                json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params}),
            )?;
            let mut reply = connection.replies.recv().map_err(|_| host_closed())?;
            if reply["id"] != id {
                return Err(protocol_error());
            }
            if let Some(code) = reply["error"]["data"].as_str() {
                return Err(plugin_error(
                    known_code(code),
                    "Runtime rejected the Source operation",
                ));
            }
            let result = reply
                .as_object_mut()
                .and_then(|object| object.remove("result"))
                .ok_or_else(protocol_error)?;
            serde_json::from_value(result).map_err(|_| protocol_error())
        })
    }
}

/// Runs an official Source executable on a multi-threaded Tokio runtime.
pub async fn run_source_plugin(kind: String) -> Result<()> {
    let mut input = BufReader::new(io::stdin());
    let mut output = io::stdout();
    let mut request = tokio::task::block_in_place(|| read(&mut input))?;
    let id = request["id"].as_u64().ok_or_else(protocol_error)?;
    let mut params = request["params"].take();
    if request["method"] != "initialize"
        || params["protocol_version"] != 2
        || params["role"] != "source"
        || kind == "external"
    {
        return Err(protocol_error());
    }
    let once = params["once"].as_bool().ok_or_else(protocol_error)?;
    let spec = Spec {
        kind: kind.clone(),
        options: serde_json::from_value(params["config"].take()).map_err(|_| protocol_error())?,
    };
    let mut source = match sources::official_source(kind.clone(), spec).and_then(|source| {
        if once && !source.finite() {
            return Err(Error::config("Source does not support finite runs"));
        }
        Ok(source)
    }) {
        Ok(source) => source,
        Err(error) => return send(&mut output, response(id, Err::<Value, _>(error))),
    };
    send(
        &mut output,
        response(
            id,
            Ok(json!({"name":kind, "role":"source", "protocol_version":2})),
        ),
    )?;
    let cancel = CancellationToken::new();
    let disconnected = cancel.clone();
    let (sender, replies) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        // Detect host exit even when a Source is waiting for its next upstream event.
        while let Ok(reply) = read(&mut input) {
            if sender.send(reply).is_err() {
                break;
            }
        }
        disconnected.cancel();
    });
    let connection = Arc::new(SourceConnection(Mutex::new(Connection {
        replies,
        output,
        next: 0,
    })));
    let context = SourceContext::plugin(cancel, once, connection.clone());
    let params = match source.run(&context).await {
        Ok(SourceExit::Finished) => json!({"exit":"finished"}),
        Ok(SourceExit::Stopped) => json!({"exit":"stopped"}),
        Err(error) => json!({"error":error.code}),
    };
    tokio::task::block_in_place(|| {
        let mut connection = connection.0.lock().map_err(Error::state)?;
        send(
            &mut connection.output,
            json!({"jsonrpc":"2.0", "method":"source.finished", "params":params}),
        )
    })
}
