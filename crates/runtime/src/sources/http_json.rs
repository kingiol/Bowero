use super::http;
use crate::{
    ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit,
    model::digest_json,
};
use async_trait::async_trait;
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use serde_json::Value;
use std::{net::IpAddr, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    url: String,
    #[serde(default)]
    items_pointer: String,
    id_pointer: String,
    token: Option<String>,
    poll_interval_seconds: Option<u64>,
    timeout_seconds: Option<u64>,
}

struct HttpJson {
    client: Client,
    url: Url,
    items_pointer: String,
    id_pointer: String,
    token: Option<String>,
    interval: Duration,
    timeout: Duration,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    let url =
        Url::parse(&options.url).map_err(|_| Error::config("Invalid HTTP JSON Source URL"))?;
    let interval = options.poll_interval_seconds.unwrap_or(30);
    let timeout = options.timeout_seconds.unwrap_or(15);
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !(options.items_pointer.is_empty() || options.items_pointer.starts_with('/'))
        || !options.id_pointer.starts_with('/')
        || !(1..=86_400).contains(&interval)
        || !(1..=90).contains(&timeout)
    {
        return Err(Error::config(
            "HTTP JSON Source requires a valid URL, JSON pointers and intervals",
        ));
    }
    if options.token.is_some()
        && url.scheme() == "http"
        && !url.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .trim_matches(['[', ']'])
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        })
    {
        return Err(Error::config(
            "HTTP JSON Source requires HTTPS for remote credentials",
        ));
    }
    Ok(Box::new(HttpJson {
        client: http::client()?,
        url,
        items_pointer: options.items_pointer,
        id_pointer: options.id_pointer,
        token: options
            .token
            .as_deref()
            .map(crate::config::resolve_secret)
            .transpose()?,
        interval: Duration::from_secs(interval),
        timeout: Duration::from_secs(timeout),
    }))
}

#[async_trait]
impl Source for HttpJson {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        while !context.cancellation().is_cancelled() {
            context.wait_for_capacity().await?;
            let delay = match self.poll(context).await {
                Ok(delay) => delay,
                Err(error)
                    if error.code == "upstream_unavailable"
                        || error.code == "upstream_response" =>
                {
                    context.report(Some(error.code))?;
                    self.interval
                }
                Err(error) => return Err(error),
            };
            context.wait(delay).await;
        }
        Ok(SourceExit::Stopped)
    }
}

impl HttpJson {
    async fn poll(&self, context: &SourceContext) -> Result<Duration> {
        let mut request = self.client.get(self.url.clone()).timeout(self.timeout);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = http::send(request, context).await?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            context.report(Some("rate_limited"))?;
            return Ok(http::retry_after(response.headers()).unwrap_or(self.interval));
        }
        if status.is_server_error() || status == StatusCode::REQUEST_TIMEOUT {
            return Err(http::unavailable());
        }
        if !status.is_success() {
            return Err(Error::new(
                "http_json_response",
                "HTTP JSON Source request was rejected",
            ));
        }
        let document: Value = http::read(response, context).await?;
        let records = document
            .pointer(&self.items_pointer)
            .and_then(Value::as_array)
            .ok_or_else(|| {
                Error::new(
                    "upstream_response",
                    "HTTP JSON Source did not receive a JSON array",
                )
            })?;
        for payload in records {
            let id = payload
                .pointer(&self.id_pointer)
                .filter(|id| {
                    id.as_str().is_some_and(|value| !value.is_empty()) || id.is_i64() || id.is_u64()
                })
                .ok_or_else(|| {
                    Error::new(
                        "upstream_response",
                        "HTTP JSON Source record has no usable ID",
                    )
                })?;
            context
                .accept(
                    InputRecord {
                        external_id: format!("{}:{}", digest_json(id), digest_json(payload)),
                        kind: Kind::Resource,
                        data_type: "http.json.v1".into(),
                        occurred_at: None,
                        payload: payload.clone(),
                        attributes: Default::default(),
                    },
                    None,
                )
                .await?;
        }
        context.report(None)?;
        Ok(self.interval)
    }
}
