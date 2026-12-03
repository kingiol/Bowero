use super::{
    google_oauth::{Credentials, GoogleOAuth},
    http,
};
use crate::{ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit};
use async_trait::async_trait;
use base64::{
    Engine,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    account: String,
    credentials_file: PathBuf,
    #[serde(default = "initial_days")]
    initial_sync_days: u32,
    #[serde(default = "poll_interval")]
    poll_interval_seconds: u64,
}

fn initial_days() -> u32 {
    7
}
fn poll_interval() -> u64 {
    60
}

struct Gmail {
    account: String,
    oauth: GoogleOAuth,
    credentials_path: PathBuf,
    initial_days: u32,
    interval: Duration,
    client: Client,
    api_root: String,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    let account = if options.account.starts_with("${secret:") {
        crate::config::resolve_secret(&options.account)?
    } else {
        options.account
    };
    if !account.contains('@')
        || !(1..=3650).contains(&options.initial_sync_days)
        || !(1..=86_400).contains(&options.poll_interval_seconds)
    {
        return Err(Error::config(
            "Gmail requires an account and valid sync intervals",
        ));
    }
    let path = config.path(options.credentials_file)?;
    let credentials = Credentials::read(&path)?;
    Ok(Box::new(Gmail {
        account,
        oauth: GoogleOAuth::new(credentials, "gmail_auth_required"),
        credentials_path: path,
        initial_days: options.initial_sync_days,
        interval: Duration::from_secs(options.poll_interval_seconds),
        client: http::client()?,
        api_root: "https://gmail.googleapis.com/gmail/v1/users/me".into(),
    }))
}

#[async_trait]
impl Source for Gmail {
    fn input_paths(&self) -> Vec<&std::path::Path> {
        vec![&self.credentials_path]
    }

    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        let baseline = self.profile(context).await?;
        let cursor = context.cursor()?;
        let mut cursor = if let Some(cursor) = cursor.as_ref().and_then(Value::as_str) {
            cursor.to_owned()
        } else {
            self.snapshot(context).await?;
            context.checkpoint(&json!(baseline))?;
            baseline
        };
        while !context.cancellation().is_cancelled() {
            if let Some(next) = self.history(context, &cursor).await? {
                context.checkpoint(&json!(next))?;
                context.report(None)?;
                cursor = next;
                context.wait(self.interval).await;
            } else {
                context.report(Some("gmail_resync_required"))?;
                let baseline = self.profile(context).await?;
                self.snapshot(context).await?;
                context.checkpoint(&json!(baseline))?;
                cursor = baseline;
                context.wait(Duration::from_secs(1)).await;
            }
        }
        Ok(SourceExit::Stopped)
    }
}

impl Gmail {
    async fn get(
        &mut self,
        context: &SourceContext,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Option<Value>> {
        let mut unauthorized = false;
        loop {
            let request = self
                .client
                .get(format!("{}/{path}", self.api_root))
                .query(query);
            let response = http::send(
                request.bearer_auth(self.oauth.token(&self.client, context).await?),
                context,
            )
            .await?;
            match response.status() {
                StatusCode::UNAUTHORIZED if !unauthorized => {
                    self.oauth.invalidate();
                    unauthorized = true;
                }
                StatusCode::TOO_MANY_REQUESTS => {
                    let wait =
                        http::retry_after(response.headers()).unwrap_or(Duration::from_secs(60));
                    context.report(Some("rate_limited"))?;
                    context.wait(wait).await;
                }
                _ => return read(response, context).await,
            }
        }
    }

    async fn profile(&mut self, context: &SourceContext) -> Result<String> {
        let profile = self.get(context, "profile", &[]).await?.ok_or_else(|| {
            Error::new("gmail_auth_required", "Could not access the Gmail account")
        })?;
        if !profile["emailAddress"]
            .as_str()
            .is_some_and(|v| v.eq_ignore_ascii_case(&self.account))
        {
            return Err(Error::new(
                "gmail_account_mismatch",
                "Gmail authorization belongs to a different account",
            ));
        }
        history_id(&profile)
    }

    async fn snapshot(&mut self, context: &SourceContext) -> Result<()> {
        let after = Utc::now().timestamp() - i64::from(self.initial_days) * 86_400;
        let filter = format!("after:{after}");
        let mut page = String::new();
        loop {
            let mut query = vec![
                ("labelIds", "INBOX"),
                ("q", filter.as_str()),
                ("maxResults", "100"),
            ];
            if !page.is_empty() {
                query.push(("pageToken", &page));
            }
            let data = self
                .get(context, "messages", &query)
                .await?
                .ok_or_else(|| Error::new("upstream_response", "Gmail Inbox was not found"))?;
            if let Some(messages) = data["messages"].as_array() {
                for msg in messages {
                    if let Some(id) = msg["id"].as_str() {
                        self.message(context, id).await?;
                    }
                }
            }
            match data["nextPageToken"].as_str() {
                Some(next) => page = next.into(),
                None => return Ok(()),
            }
        }
    }

    async fn history(&mut self, context: &SourceContext, cursor: &str) -> Result<Option<String>> {
        let mut page = String::new();
        loop {
            let mut query = vec![
                ("startHistoryId", cursor),
                ("labelId", "INBOX"),
                ("historyTypes", "messageAdded"),
                ("historyTypes", "labelAdded"),
            ];
            if !page.is_empty() {
                query.push(("pageToken", &page));
            }
            let Some(data) = self.get(context, "history", &query).await? else {
                return Ok(None);
            };
            if let Some(events) = data["history"].as_array() {
                let mut ids = BTreeSet::new();
                for event in events {
                    for category in ["messagesAdded", "labelsAdded"] {
                        if let Some(items) = event[category].as_array() {
                            for item in items {
                                if let Some(id) = item["message"]["id"].as_str() {
                                    ids.insert(id);
                                }
                            }
                        }
                    }
                }
                for id in ids {
                    self.message(context, id).await?;
                }
            }
            match data["nextPageToken"].as_str() {
                Some(next) => page = next.into(),
                None => return history_id(&data).map(Some),
            }
        }
    }

    async fn message(&mut self, context: &SourceContext, id: &str) -> Result<()> {
        if id.is_empty()
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return Err(Error::new(
                "upstream_response",
                "Gmail returned an invalid message ID",
            ));
        }
        let Some(data) = self
            .get(context, &format!("messages/{id}"), &[("format", "full")])
            .await?
        else {
            return Ok(());
        };
        if data["labelIds"]
            .as_array()
            .is_none_or(|labels| !labels.iter().any(|v| v == "INBOX"))
        {
            return Ok(());
        }
        context.accept(normalize(id, &data), None).await
    }
}

async fn read(response: reqwest::Response, context: &SourceContext) -> Result<Option<Value>> {
    match response.status() {
        StatusCode::NOT_FOUND => Ok(None),
        StatusCode::UNAUTHORIZED | StatusCode::BAD_REQUEST | StatusCode::FORBIDDEN => {
            Err(Error::new(
                "gmail_auth_required",
                "Gmail access was denied or requires authorization",
            ))
        }
        status if status.is_server_error() => Err(http::unavailable()),
        status if status.is_success() => http::read(response, context).await.map(Some),
        _ => Err(Error::new(
            "upstream_response",
            "Gmail returned an unexpected status",
        )),
    }
}

fn history_id(value: &Value) -> Result<String> {
    value["historyId"]
        .as_str()
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_owned)
        .ok_or_else(|| {
            Error::new(
                "upstream_response",
                "Gmail returned no usable history position",
            )
        })
}

fn normalize(id: &str, value: &Value) -> InputRecord {
    let message = &value["payload"];
    let header = |name: &str| {
        message["headers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| {
                item["name"]
                    .as_str()
                    .is_some_and(|key| key.eq_ignore_ascii_case(name))
            })
            .and_then(|item| item["value"].as_str())
            .map(|text| truncate(text, 4096))
    };
    let mut parts = Parts::default();
    parts.collect(message);
    let body = parts.plain.or(parts.html).unwrap_or_default();
    let truncated = parts.truncated || body.len() > 128 * 1024;
    let occurred_at = value["internalDate"]
        .as_str()
        .and_then(|n| n.parse().ok())
        .and_then(DateTime::from_timestamp_millis);
    InputRecord {
        external_id: id.into(),
        kind: Kind::Resource,
        data_type: "communication.email.v1".into(),
        occurred_at,
        attributes: BTreeMap::new(),
        payload: json!({
            "id": id, "thread_id":value["threadId"], "from":header("From"), "to":header("To"),
            "cc":header("Cc"), "subject":header("Subject"), "date":header("Date"),
            "internal_date":value["internalDate"], "body":truncate(&body, 128*1024),
            "body_truncated":truncated, "attachments":parts.attachments
        }),
    }
}

#[derive(Default)]
struct Parts {
    plain: Option<String>,
    html: Option<String>,
    truncated: bool,
    attachments: Vec<Value>,
}

impl Parts {
    fn collect(&mut self, part: &Value) {
        let name = part["filename"].as_str().unwrap_or("");
        let mime = part["mimeType"].as_str().unwrap_or("");
        let content = &part["body"];
        if !name.is_empty() {
            if self.attachments.len() < 32 {
                self.attachments.push(json!({"filename":truncate(name,256), "mime_type":truncate(mime,128), "size":content["size"]}));
            }
            return;
        }
        let target = match mime {
            "text/plain" => Some(&mut self.plain),
            "text/html" => Some(&mut self.html),
            _ => None,
        };
        if let Some(target) = target.filter(|slot| slot.is_none()) {
            if let Some(data) = content["data"].as_str() {
                if let Ok(data) = URL_SAFE_NO_PAD
                    .decode(data)
                    .or_else(|_| URL_SAFE.decode(data))
                {
                    *target = Some(String::from_utf8_lossy(&data).into_owned());
                }
            } else if content["attachmentId"].is_string() {
                self.truncated = true;
            }
        }
        if let Some(parts) = part["parts"].as_array() {
            for child in parts {
                self.collect(child);
            }
        }
    }
}

fn truncate(text: &str, limit: usize) -> &str {
    let mut end = limit.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Limits, State};
    use axum::{
        Json, Router,
        extract::State as AxumState,
        http::HeaderMap,
        response::IntoResponse,
        routing::{get, post},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    use tokio_util::sync::CancellationToken;

    struct Server {
        tokens: AtomicUsize,
        snapshots: AtomicUsize,
        offline_mail: AtomicBool,
        revoke: AtomicBool,
    }

    #[tokio::test]
    async fn refreshes_token_resumes_history_and_resyncs_expired_cursor() {
        let mock = Arc::new(Server {
            tokens: AtomicUsize::new(0),
            snapshots: AtomicUsize::new(0),
            offline_mail: AtomicBool::new(false),
            revoke: AtomicBool::new(false),
        });
        let routes = Router::new()
            .route("/token", post(|AxumState(server): AxumState<Arc<Server>>| async move {
                if server.revoke.load(Ordering::Relaxed) {
                    return (StatusCode::BAD_REQUEST, Json(json!({"error":"invalid_grant"})));
                }
                let n = server.tokens.fetch_add(1, Ordering::Relaxed) + 1;
                (StatusCode::OK, Json(json!({"access_token":format!("token-{n}"),"expires_in":3600})))
            }))
            .route("/profile", get(|AxumState(server): AxumState<Arc<Server>>, headers: HeaderMap| async move {
                if headers.get("authorization").is_some_and(|v| v == "Bearer token-1") {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                let history_id = if server.offline_mail.load(Ordering::Relaxed) { "300" } else { "100" };
                Json(json!({"emailAddress":"tester@example.com", "historyId":history_id})).into_response()
            }))
            .route("/messages", get(|AxumState(server): AxumState<Arc<Server>>| async move {
                server.snapshots.fetch_add(1, Ordering::Relaxed);
                let mut messages = vec![json!({"id":"initial"})];
                if server.offline_mail.load(Ordering::Relaxed) {
                    messages.extend([json!({"id":"incremental"}), json!({"id":"while-offline"})]);
                }
                Json(json!({"messages":messages}))
            }))
            .route("/messages/{id}", get(|axum::extract::Path(id): axum::extract::Path<String>| async move {
                Json(json!({
                    "id":id,"labelIds":["INBOX"],"threadId":"first","internalDate":"1712300000000",
                    "payload":{"mimeType":"text/plain","headers":[{"name":"Subject","value":"Test"}],
                               "body":{"data":"aGVsbG8"}},
                }))
            }))
            .route("/history", get(|axum::extract::Query(query): axum::extract::Query<BTreeMap<String,String>>| async move {
                let (next, message) = match query["startHistoryId"].as_str() {
                    "100" => ("200", "incremental"),
                    "200" => ("300", "while-offline"),
                    "300" | "400" => return Json(json!({"historyId":"400"})).into_response(),
                    _ => return StatusCode::NOT_FOUND.into_response(),
                };
                Json(json!({"historyId":next,"history":[{"messagesAdded":[{"message":{"id":message}}]}]})).into_response()
            }))
            .with_state(mock.clone());
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = format!("http://{}", socket.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(socket, routes).await.unwrap() });

        let directory = tempfile::tempdir().unwrap();
        let state = Arc::new(State::open(directory.path(), Limits::default()).unwrap());
        let context = SourceContext::local(
            CancellationToken::new(),
            false,
            crate::components::LocalSourceContext {
                state: state.clone(),
                pipeline: "gmail".into(),
                instance: "inbox".into(),
                plugin: "gmail".into(),
                sinks: vec!["db".into()].into(),
                processors: Vec::new().into(),
            },
        );
        let mut source = Gmail {
            account: "tester@example.com".into(),
            oauth: GoogleOAuth::new(
                Credentials {
                    client_id: "client".into(),
                    client_secret: "secret".into(),
                    refresh_token: "refresh".into(),
                },
                "gmail_auth_required",
            )
            .with_token_url(format!("{root}/token")),
            credentials_path: directory.path().join("unused"),
            initial_days: 7,
            interval: Duration::from_secs(30),
            client: http::client().unwrap(),
            api_root: root.clone(),
        };

        for (expected_cursor, snapshots, expected_ids) in [
            ("200", 1, ["initial", "incremental"].as_slice()),
            ("300", 1, ["while-offline"].as_slice()),
            ("400", 2, &[]),
        ] {
            if snapshots == 2 {
                context.checkpoint(&json!("expired")).unwrap();
            }
            let mut task_context = context.clone();
            task_context.cancel = CancellationToken::new();
            let run_context = task_context.clone();
            let running = tokio::spawn(async move {
                let outcome = source.run(&run_context).await;
                (source, outcome)
            });
            tokio::time::timeout(Duration::from_secs(6), async {
                while task_context.cursor().unwrap() != Some(json!(expected_cursor)) {
                    assert!(
                        !running.is_finished(),
                        "Gmail source stopped before committing the history"
                    );
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            task_context.cancellation().cancel();
            let (returned_source, outcome) = running.await.unwrap();
            source = returned_source;
            assert_eq!(outcome.unwrap(), SourceExit::Stopped);
            assert_eq!(mock.snapshots.load(Ordering::Relaxed), snapshots);
            for id in expected_ids {
                let record = state.next("db").unwrap().unwrap();
                assert_eq!(record.record.source.external_id, *id);
                assert_eq!(record.record.payload["body"], "hello");
                state.settle(&record, None).unwrap();
            }
            assert!(state.next("db").unwrap().is_none());
            if expected_cursor == "200" {
                mock.offline_mail.store(true, Ordering::Relaxed);
            }
        }
        assert_eq!(mock.tokens.load(Ordering::Relaxed), 2);
        mock.revoke.store(true, Ordering::Relaxed);
        source.oauth.invalidate();
        assert_eq!(
            source
                .oauth
                .token(&source.client, &context)
                .await
                .unwrap_err()
                .code,
            "gmail_auth_required"
        );
        server.abort();
    }
}
