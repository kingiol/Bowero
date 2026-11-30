use super::http;
use crate::model::digest_json;
use crate::{ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit};
use async_trait::async_trait;
use reqwest::{Client, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    project: String,
    token: Option<String>,
    #[serde(default = "default_interval")]
    poll_interval_seconds: u64,
}

fn default_interval() -> u64 {
    300
}

struct GitLab {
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
            && part.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b' ')
            })
    };
    if options.project.is_empty()
        || options.project.starts_with('/')
        || options.project.ends_with('/')
        || !options.project.split('/').all(valid)
        || !(1..=86_400).contains(&options.poll_interval_seconds)
    {
        return Err(Error::config(
            "GitLab requires a valid project path and poll interval",
        ));
    }
    Ok(Box::new(GitLab {
        url: format!(
            "https://gitlab.com/api/v4/projects/{}/issues",
            options.project.replace('/', "%2F")
        ),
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
impl Source for GitLab {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        while !context.cancellation().is_cancelled() {
            self.scan(context).await?;
            context.wait(self.interval).await;
        }
        Ok(SourceExit::Stopped)
    }
}

impl GitLab {
    async fn scan(&self, context: &SourceContext) -> Result<()> {
        let mut page = 1_u32;
        loop {
            let response = self.page(context, page).await?;
            let has_more = response
                .headers()
                .get("x-next-page")
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| !value.is_empty());
            let issues: Vec<Value> = http::read(response, context).await?;
            for issue in issues {
                context.accept(record(issue)?, None).await?;
            }
            if !has_more {
                break;
            }
            page += 1;
        }
        context.report(None)
    }

    async fn page(&self, context: &SourceContext, page: u32) -> Result<Response> {
        loop {
            let mut request = self.client.get(&self.url).query(&[
                ("state", "all"),
                ("per_page", "100"),
                ("page", &page.to_string()),
            ]);
            if let Some(token) = &self.token {
                request = request.header("PRIVATE-TOKEN", token);
            }
            let response = http::send(request, context).await?;
            if response.status() == StatusCode::TOO_MANY_REQUESTS {
                context.report(Some("rate_limited"))?;
                context
                    .wait(http::retry_after(response.headers()).unwrap_or(self.interval))
                    .await;
                continue;
            }
            if response.status().is_server_error()
                || response.status() == StatusCode::REQUEST_TIMEOUT
            {
                return Err(http::unavailable());
            }
            if matches!(
                response.status(),
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
            ) {
                return Err(Error::new(
                    "gitlab_access",
                    "GitLab rejected the project request",
                ));
            }
            if !response.status().is_success() {
                return Err(Error::new(
                    "gitlab_response",
                    "GitLab returned an unexpected response",
                ));
            }
            return Ok(response);
        }
    }
}

fn record(issue: Value) -> Result<InputRecord> {
    let id = issue["id"]
        .as_u64()
        .ok_or_else(|| Error::new("gitlab_response", "GitLab Issue is missing its ID"))?;
    let payload = json!({
        "id": id,
        "iid": issue["iid"],
        "project_id": issue["project_id"],
        "title": issue["title"],
        "description": issue["description"],
        "state": issue["state"],
        "url": issue["web_url"],
        "created_at": issue["created_at"],
        "updated_at": issue["updated_at"],
        "author": issue["author"],
        "labels": issue["labels"],
    });
    Ok(InputRecord {
        external_id: format!("{id}:{}", digest_json(&payload)),
        kind: Kind::Resource,
        data_type: "gitlab.issue.v1".into(),
        occurred_at: issue["updated_at"]
            .as_str()
            .and_then(|value| value.parse().ok()),
        payload,
        attributes: BTreeMap::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_issue_versions_by_payload() {
        let issue = json!({
            "id": 42,
            "iid": 7,
            "project_id": 9,
            "title": "Initial",
            "description": "body",
            "state": "opened",
            "web_url": "https://gitlab.com/example/project/-/issues/7",
            "created_at": "2026-11-30T12:00:00Z",
            "updated_at": "2026-11-30T12:00:00Z",
            "author": {"username": "alice"},
            "labels": ["bug"],
        });
        let first = record(issue.clone()).unwrap();
        let mut edited = issue;
        edited["title"] = json!("Edited");
        let second = record(edited).unwrap();
        assert_eq!(first.kind, Kind::Resource);
        assert_eq!(first.data_type, "gitlab.issue.v1");
        assert_ne!(first.external_id, second.external_id);
    }
}
