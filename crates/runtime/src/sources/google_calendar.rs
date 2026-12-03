use super::{
    google_oauth::{Credentials, GoogleOAuth},
    http,
};
use crate::{
    ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit,
    model::digest_json,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

const AUTH_REQUIRED: &str = "google_calendar_auth_required";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    calendar_id: String,
    credentials_file: PathBuf,
    #[serde(default = "poll_interval")]
    poll_interval_seconds: u64,
}

fn poll_interval() -> u64 {
    60
}

struct GoogleCalendar {
    calendar_id: String,
    credentials_path: PathBuf,
    oauth: GoogleOAuth,
    client: Client,
    events_url: Url,
    interval: Duration,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventsPage {
    #[serde(default)]
    items: Vec<Value>,
    next_page_token: Option<String>,
    next_sync_token: Option<String>,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    if options.calendar_id.trim().is_empty()
        || options.calendar_id.chars().any(char::is_control)
        || matches!(options.calendar_id.as_str(), "." | "..")
        || !(1..=86_400).contains(&options.poll_interval_seconds)
    {
        return Err(Error::config(
            "Google Calendar requires a calendar ID and valid polling interval",
        ));
    }
    let mut events_url = Url::parse("https://www.googleapis.com/calendar/v3/calendars")
        .expect("valid Google Calendar API root");
    events_url
        .path_segments_mut()
        .expect("hierarchical URL")
        .push(&options.calendar_id)
        .push("events");
    let credentials_path = config.path(options.credentials_file)?;
    Ok(Box::new(GoogleCalendar {
        calendar_id: options.calendar_id,
        oauth: GoogleOAuth::new(Credentials::read(&credentials_path)?, AUTH_REQUIRED),
        credentials_path,
        client: http::client()?,
        events_url,
        interval: Duration::from_secs(options.poll_interval_seconds),
    }))
}

#[async_trait]
impl Source for GoogleCalendar {
    fn input_paths(&self) -> Vec<&std::path::Path> {
        vec![&self.credentials_path]
    }

    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        while !context.cancellation().is_cancelled() {
            context.wait_for_capacity().await?;
            match self.poll(context).await {
                Ok(()) => context.report(None)?,
                Err(error) if matches!(error.code, "upstream_unavailable" | "rate_limited") => {
                    context.report(Some(error.code))?;
                }
                Err(error) => return Err(error),
            }
            context.wait(self.interval).await;
        }
        Ok(SourceExit::Stopped)
    }
}

impl GoogleCalendar {
    async fn poll(&mut self, context: &SourceContext) -> Result<()> {
        let checkpoint = context.cursor()?;
        let sync = checkpoint.as_ref().and_then(Value::as_str);
        let next = if let Some(next) = self.scan(context, sync).await? {
            next
        } else {
            context.report(Some("google_calendar_resync_required"))?;
            self.scan(context, None).await?.ok_or_else(|| {
                Error::new(
                    "upstream_response",
                    "Google Calendar rejected the initial scan",
                )
            })?
        };
        context.checkpoint(&json!(next))
    }

    async fn scan(
        &mut self,
        context: &SourceContext,
        sync: Option<&str>,
    ) -> Result<Option<String>> {
        let mut page_token = None;
        loop {
            let mut query = vec![("showDeleted", "true"), ("singleEvents", "false")];
            if let Some(sync) = sync {
                query.push(("syncToken", sync));
            }
            if let Some(page) = page_token.as_deref() {
                query.push(("pageToken", page));
            }
            let Some(page) = self.fetch(context, &query, sync.is_some()).await? else {
                return Ok(None);
            };
            for event in page.items {
                context
                    .accept(event_record(&self.calendar_id, event)?, None)
                    .await?;
            }
            if let Some(next) = page.next_page_token.filter(|token| !token.is_empty()) {
                if page_token.as_ref() == Some(&next) {
                    return Err(Error::new(
                        "upstream_response",
                        "Google Calendar repeated a page token",
                    ));
                }
                page_token = Some(next);
                continue;
            }
            return page
                .next_sync_token
                .filter(|token| !token.is_empty())
                .map(Some)
                .ok_or_else(|| {
                    Error::new(
                        "upstream_response",
                        "Google Calendar returned no sync token",
                    )
                });
        }
    }

    async fn fetch(
        &mut self,
        context: &SourceContext,
        query: &[(&str, &str)],
        incremental: bool,
    ) -> Result<Option<EventsPage>> {
        let mut refreshed = false;
        loop {
            let token = self.oauth.token(&self.client, context).await?;
            let response = http::send(
                self.client
                    .get(self.events_url.clone())
                    .query(query)
                    .bearer_auth(token),
                context,
            )
            .await?;
            let status = response.status();
            match status {
                StatusCode::UNAUTHORIZED if !refreshed => {
                    self.oauth.invalidate();
                    refreshed = true;
                }
                StatusCode::GONE if incremental => return Ok(None),
                StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN => {
                    let retry = http::retry_after(response.headers());
                    if status == StatusCode::FORBIDDEN {
                        let body: Value = http::read(response, context).await?;
                        let limited = body["error"]["errors"].as_array().is_some_and(|errors| {
                            errors.iter().any(|error| {
                                matches!(
                                    error["reason"].as_str(),
                                    Some("rateLimitExceeded" | "userRateLimitExceeded")
                                )
                            })
                        });
                        if !limited {
                            return Err(Error::new(
                                AUTH_REQUIRED,
                                "Google Calendar access was denied",
                            ));
                        }
                    }
                    context.report(Some("rate_limited"))?;
                    context.wait(retry.unwrap_or(self.interval)).await;
                    return Err(Error::new(
                        "rate_limited",
                        "Google Calendar rate limited the request",
                    ));
                }
                StatusCode::UNAUTHORIZED | StatusCode::NOT_FOUND => {
                    return Err(Error::new(
                        AUTH_REQUIRED,
                        "Google Calendar is unavailable to these credentials",
                    ));
                }
                status if status.is_server_error() || status == StatusCode::REQUEST_TIMEOUT => {
                    return Err(http::unavailable());
                }
                status if status.is_success() => {
                    return http::read(response, context).await.map(Some);
                }
                _ => {
                    return Err(Error::new(
                        "upstream_response",
                        "Google Calendar returned an unexpected status",
                    ));
                }
            }
        }
    }
}

fn event_record(calendar_id: &str, event: Value) -> Result<InputRecord> {
    let id = event["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            Error::new(
                "upstream_response",
                "Google Calendar event has no identifier",
            )
        })?;
    let cancelled = event["status"] == "cancelled";
    let occurred_at = event["updated"].as_str().and_then(|updated| {
        DateTime::parse_from_rfc3339(updated)
            .ok()
            .map(|date| date.with_timezone(&Utc))
    });
    Ok(InputRecord {
        external_id: format!(
            "{}:{}",
            digest_json(&[calendar_id, id]),
            digest_json(&event)
        ),
        kind: if cancelled {
            Kind::Change
        } else {
            Kind::Resource
        },
        data_type: "google_calendar.event.v1".into(),
        occurred_at,
        payload: event,
        attributes: [("calendar_id".into(), json!(calendar_id))].into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        components::LocalSourceContext,
        state::{Limits, State},
    };
    use axum::{
        Json, Router,
        extract::Query,
        http::HeaderMap,
        response::IntoResponse,
        routing::{get, post},
    };
    use std::{
        collections::HashMap,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn replays_incomplete_scans_and_resyncs_after_expiration() {
        let second_page_attempts = Arc::new(AtomicUsize::new(0));
        let router = Router::new()
            .route("/token", post(|| async { Json(json!({"access_token": "fixture"})) }))
            .route("/events", get(move |headers: HeaderMap, Query(query): Query<HashMap<String, String>>| {
                assert_eq!(headers["authorization"], "Bearer fixture");
                assert_eq!(query["showDeleted"], "true");
                assert_eq!(query["singleEvents"], "false");
                let response = match (query.get("syncToken").map(String::as_str), query.get("pageToken").map(String::as_str)) {
                    (None, None) => Json(json!({"items":[{"id":"event-a","summary":"First"}],"nextPageToken":"page-2"})).into_response(),
                    (None, Some("page-2")) => match second_page_attempts.fetch_add(1, Ordering::Relaxed) {
                        0 => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                        _ => Json(json!({"items":[{"id":"event-b","summary":"Second"}],"nextSyncToken":"initial"})).into_response(),
                    },
                    (Some("initial"), None) => Json(json!({
                        "items":[{"id":"event-a","summary":"Modified"},{"id":"event-b","status":"cancelled"}],
                        "nextSyncToken":"incremental"
                    })).into_response(),
                    (Some("incremental"), None) => StatusCode::GONE.into_response(),
                    _ => panic!("Unexpected Google Calendar request: {query:?}"),
                };
                async { response }
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        let mock = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let directory = tempfile::tempdir().unwrap();
        let open_context = || {
            let state = Arc::new(State::open(directory.path(), Limits::default()).unwrap());
            let context = SourceContext::local(
                CancellationToken::new(),
                false,
                LocalSourceContext {
                    state: state.clone(),
                    pipeline: "calendar".into(),
                    instance: "calendar".into(),
                    plugin: "google_calendar".into(),
                    sinks: vec!["db".into()].into(),
                    processors: Vec::new().into(),
                },
            );
            (state, context)
        };
        let new_source = || GoogleCalendar {
            calendar_id: "tester@example.com".into(),
            credentials_path: directory.path().join("unused"),
            client: http::client().unwrap(),
            events_url: Url::parse(&format!("{root}/events")).unwrap(),
            interval: Duration::from_secs(1),
            oauth: GoogleOAuth::new(
                Credentials {
                    client_id: "client".into(),
                    client_secret: "secret".into(),
                    refresh_token: "refresh".into(),
                },
                AUTH_REQUIRED,
            )
            .with_token_url(format!("{root}/token")),
        };

        let (state, context) = open_context();
        assert_eq!(
            new_source().poll(&context).await.unwrap_err().code,
            "upstream_unavailable"
        );
        assert_eq!(context.cursor().unwrap(), None);
        assert_eq!(state.sink_status("db").unwrap().pending, 1);
        drop((state, context));

        let (state, context) = open_context();
        let mut source = new_source();
        source.poll(&context).await.unwrap();
        assert_eq!(context.cursor().unwrap(), Some(json!("initial")));
        assert_eq!(state.sink_status("db").unwrap().pending, 2);
        source.poll(&context).await.unwrap();
        assert_eq!(context.cursor().unwrap(), Some(json!("incremental")));
        source.poll(&context).await.unwrap();
        assert_eq!(context.cursor().unwrap(), Some(json!("initial")));

        let mut events = Vec::new();
        while let Some(delivery) = state.next("db").unwrap() {
            events.push(delivery.record.payload.clone());
            assert_eq!(delivery.record.source.plugin, "google_calendar");
            assert_eq!(delivery.record.data_type, "google_calendar.event.v1");
            if delivery.record.payload["status"] == "cancelled" {
                assert_eq!(delivery.record.kind, Kind::Change);
            }
            state.settle(&delivery, None).unwrap();
        }
        assert_eq!(events.len(), 4);
        assert!(events.contains(&json!({"id":"event-a","summary":"Modified"})));
        assert!(events.contains(&json!({"id":"event-b","status":"cancelled"})));
        mock.abort();
    }
}
