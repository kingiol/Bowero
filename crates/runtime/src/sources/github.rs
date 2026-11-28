use super::http;
use crate::model::digest_json;
use crate::{ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit};
use async_trait::async_trait;
use chrono::Utc;
use reqwest::{Client, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    repository: String,
    token: Option<String>,
    #[serde(default = "default_interval")]
    poll_interval_seconds: u64,
}

fn default_interval() -> u64 {
    300
}

struct GitHub {
    url: String,
    token: Option<String>,
    interval: Duration,
    client: Client,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    let valid = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
    };
    if !options
        .repository
        .split_once('/')
        .is_some_and(|(owner, repo)| valid(owner) && valid(repo))
        || !(1..=86_400).contains(&options.poll_interval_seconds)
    {
        return Err(Error::config(
            "GitHub requires an owner/repo and a valid poll interval",
        ));
    }
    Ok(Box::new(GitHub {
        url: format!("https://api.github.com/repos/{}/issues", options.repository),
        token: options
            .token
            .as_deref()
            .map(crate::config::resolve_secret)
            .transpose()?,
        interval: Duration::from_secs(options.poll_interval_seconds),
        client: http::client()?,
    }))
}

#[async_trait]
impl Source for GitHub {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        while !context.cancellation().is_cancelled() {
            self.scan(context).await?;
            context.wait(self.interval).await;
        }
        Ok(SourceExit::Stopped)
    }
}

impl GitHub {
    async fn scan(&self, context: &SourceContext) -> Result<()> {
        for page in 1_u32.. {
            let response = self.page(context, page).await?;
            let has_more = response
                .headers()
                .get("link")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|value| value.split(',').any(|part| part.contains("rel=\"next\"")));
            let issues: Vec<Value> = http::read(response, context).await?;
            for issue in issues {
                if let Some(input) = record(issue)? {
                    context.accept(input, None).await?;
                }
            }
            if !has_more {
                break;
            }
        }
        context.report(None)
    }

    async fn page(&self, context: &SourceContext, page: u32) -> Result<Response> {
        loop {
            let mut request = self
                .client
                .get(&self.url)
                .header("Accept", "application/vnd.github+json")
                .query(&[
                    ("state", "all"),
                    ("per_page", "50"),
                    ("page", &page.to_string()),
                ]);
            if let Some(token) = &self.token {
                request = request.bearer_auth(token);
            }
            let response = http::send(request, context).await?;
            let headers = response.headers();
            let retry = http::retry_after(headers);
            let rate = headers
                .get("x-ratelimit-remaining")
                .is_some_and(|v| v == "0");
            if response.status() == StatusCode::TOO_MANY_REQUESTS
                || (response.status() == StatusCode::FORBIDDEN && (rate || retry.is_some()))
            {
                let rate_reset = headers
                    .get("x-ratelimit-reset")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<i64>().ok())
                    .map(|reset| {
                        Duration::from_secs(
                            reset
                                .saturating_sub(Utc::now().timestamp())
                                .clamp(1, 86_400) as u64,
                        )
                    });
                context.report(Some("rate_limited"))?;
                context
                    .wait(retry.or(rate_reset).unwrap_or(Duration::from_secs(60)))
                    .await;
                continue;
            }
            if response.status().is_server_error() {
                return Err(http::unavailable());
            }
            if !response.status().is_success() {
                return Err(Error::new(
                    "github_access",
                    "GitHub rejected the repository request",
                ));
            }
            return Ok(response);
        }
    }
}

fn record(issue: Value) -> Result<Option<InputRecord>> {
    if issue.get("pull_request").is_some() {
        return Ok(None);
    }
    let id = issue["id"]
        .as_u64()
        .ok_or_else(|| Error::new("upstream_response", "GitHub Issue is missing its ID"))?;
    let payload = json!({
        "id":id, "number":issue["number"], "title":issue["title"], "body":issue["body"],
        "state":issue["state"], "url":issue["html_url"], "created_at":issue["created_at"],
        "updated_at":issue["updated_at"], "author":issue["user"]["login"],
    });
    Ok(Some(InputRecord {
        external_id: format!("{id}:{}", digest_json(&payload)),
        kind: Kind::Resource,
        data_type: "github.issue.v1".into(),
        occurred_at: issue["updated_at"].as_str().and_then(|v| v.parse().ok()),
        payload,
        attributes: BTreeMap::new(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Limits, State};
    use axum::{
        Json, Router,
        extract::{Query, State as AxumState},
        response::IntoResponse,
        routing::get,
    };
    use std::sync::{Arc, Mutex};
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn retries_rate_limited_page_without_restarting_the_scan() {
        let pages = Arc::new(Mutex::new(Vec::new()));
        let server = Router::new()
            .route(
                "/",
                get(
                    |AxumState(pages): AxumState<Arc<Mutex<Vec<u32>>>>,
                     Query(params): Query<BTreeMap<String, String>>| async move {
                        let page = params["page"].parse::<u32>().unwrap();
                        let mut pages = pages.lock().unwrap();
                        pages.push(page);
                        match (page, pages.len()) {
                            (1, _) => (
                                [("link", "</?page=2>; rel=\"next\"")],
                                Json(json!([{"id":1, "number":1},{"id":99,"pull_request":{}}])),
                            )
                                .into_response(),
                            (2, 2) => (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "1")])
                                .into_response(),
                            (2, _) => Json(json!([{"id":2,"number":2}])).into_response(),
                            _ => StatusCode::NOT_FOUND.into_response(),
                        }
                    },
                ),
            )
            .with_state(pages.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let mock = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let directory = tempfile::tempdir().unwrap();
        let state = Arc::new(State::open(directory.path(), Limits::default()).unwrap());
        let context = SourceContext::local(
            CancellationToken::new(),
            false,
            crate::components::LocalSourceContext {
                state: state.clone(),
                pipeline: "github".into(),
                instance: "issues".into(),
                plugin: "github_issues".into(),
                sinks: vec!["db".into()].into(),
                processors: Vec::new().into(),
            },
        );
        let source = GitHub {
            url,
            token: None,
            interval: Duration::from_secs(5),
            client: http::client().unwrap(),
        };
        tokio::time::timeout(Duration::from_secs(6), source.scan(&context))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(*pages.lock().unwrap(), [1, 2, 2]);
        assert_eq!(state.sink_status("db").unwrap().pending, 2);
        assert_eq!(state.source_status("issues").unwrap().error_code, None);
        mock.abort();
    }
}
