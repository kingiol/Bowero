use super::http;
use crate::{
    ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit,
    model::digest_json,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use quick_xml::{Reader, events::Event, name::QName};
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use serde_json::json;
use std::{net::IpAddr, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    url: String,
    token: Option<String>,
    poll_interval_seconds: Option<u64>,
    timeout_seconds: Option<u64>,
}

struct RssAtom {
    client: Client,
    url: Url,
    token: Option<String>,
    interval: Duration,
    timeout: Duration,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    let url =
        Url::parse(&options.url).map_err(|_| Error::config("Invalid RSS or Atom Source URL"))?;
    let interval = options.poll_interval_seconds.unwrap_or(300);
    let timeout = options.timeout_seconds.unwrap_or(30);
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !(1..=86_400).contains(&interval)
        || !(1..=90).contains(&timeout)
    {
        return Err(Error::config(
            "RSS or Atom Source requires a valid URL and intervals",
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
            "RSS or Atom Source requires HTTPS for remote credentials",
        ));
    }
    Ok(Box::new(RssAtom {
        client: http::client()?,
        url,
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
impl Source for RssAtom {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        while !context.cancellation().is_cancelled() {
            context.wait_for_capacity().await?;
            let delay = match self.poll(context).await {
                Ok(()) => self.interval,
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

impl RssAtom {
    async fn poll(&self, context: &SourceContext) -> Result<()> {
        let mut request = self.client.get(self.url.clone()).timeout(self.timeout);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = http::send(request, context).await?;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            context.report(Some("rate_limited"))?;
            context
                .wait(http::retry_after(response.headers()).unwrap_or(self.interval))
                .await;
            return Ok(());
        }
        if response.status().is_server_error() || response.status() == StatusCode::REQUEST_TIMEOUT {
            return Err(http::unavailable());
        }
        if !response.status().is_success() {
            return Err(Error::new(
                "upstream_response",
                "RSS or Atom request was rejected",
            ));
        }
        let body = http::read_bytes(response, context).await?;
        for item in parse_feed(&body)? {
            context.accept(item, None).await?;
        }
        context.report(None)
    }
}

#[derive(Default)]
struct FeedItem {
    id: Option<String>,
    link: Option<String>,
    title: Option<String>,
    summary: Option<String>,
    content: Option<String>,
    published: Option<String>,
    updated: Option<String>,
}

fn parse_feed(body: &[u8]) -> Result<Vec<InputRecord>> {
    let mut reader = Reader::from_reader(body);
    reader.config_mut().trim_text(true);
    let mut buffer = Vec::new();
    let mut items = Vec::new();
    loop {
        match reader
            .read_event_into(&mut buffer)
            .map_err(|_| Error::new("upstream_response", "RSS or Atom XML is invalid"))?
        {
            Event::Start(start)
                if is_name(start.local_name().as_ref(), b"item")
                    || is_name(start.local_name().as_ref(), b"entry") =>
            {
                items.push(parse_item(&mut reader, start.name())?);
            }
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    if items.is_empty() {
        return Err(Error::new(
            "upstream_response",
            "RSS or Atom feed has no entries",
        ));
    }
    items.into_iter().map(to_record).collect()
}

fn parse_item(reader: &mut Reader<&[u8]>, end: QName<'_>) -> Result<FeedItem> {
    let mut item = FeedItem::default();
    let mut buffer = Vec::new();
    loop {
        match reader
            .read_event_into(&mut buffer)
            .map_err(|_| Error::new("upstream_response", "RSS or Atom XML is invalid"))?
        {
            Event::Start(start) => {
                let name = start.local_name();
                let field = if is_name(name.as_ref(), b"title") {
                    Some("title")
                } else if is_name(name.as_ref(), b"description")
                    || is_name(name.as_ref(), b"summary")
                {
                    Some("summary")
                } else if is_name(name.as_ref(), b"content") {
                    Some("content")
                } else if is_name(name.as_ref(), b"id") || is_name(name.as_ref(), b"guid") {
                    Some("id")
                } else if is_name(name.as_ref(), b"published") || is_name(name.as_ref(), b"pubDate")
                {
                    Some("published")
                } else if is_name(name.as_ref(), b"updated") {
                    Some("updated")
                } else if is_name(name.as_ref(), b"link") {
                    if let Some(link) = start
                        .attributes()
                        .flatten()
                        .find(|attribute| attribute.key.local_name().as_ref() == b"href")
                    {
                        item.link = Some(String::from_utf8_lossy(&link.value).trim().to_owned());
                    } else {
                        item.link = Some(
                            reader
                                .read_text(start.name())
                                .map_err(|_| {
                                    Error::new("upstream_response", "RSS or Atom XML is invalid")
                                })?
                                .into_owned(),
                        );
                    }
                    None
                } else {
                    None
                };
                if let Some(field) = field {
                    let value = reader
                        .read_text(start.name())
                        .map_err(|_| Error::new("upstream_response", "RSS or Atom XML is invalid"))?
                        .into_owned();
                    match field {
                        "title" => item.title = Some(value),
                        "summary" => item.summary = Some(value),
                        "content" => item.content = Some(value),
                        "id" => item.id = Some(value),
                        "published" => item.published = Some(value),
                        "updated" => item.updated = Some(value),
                        _ => {}
                    }
                }
            }
            Event::Empty(start) if is_name(start.local_name().as_ref(), b"link") => {
                if let Some(link) = start
                    .attributes()
                    .flatten()
                    .find(|attribute| attribute.key.local_name().as_ref() == b"href")
                {
                    item.link = Some(String::from_utf8_lossy(&link.value).trim().to_owned());
                }
            }
            Event::End(done) if done.name() == end => break,
            Event::Eof => {
                return Err(Error::new(
                    "upstream_response",
                    "RSS or Atom item is incomplete",
                ));
            }
            _ => {}
        }
        buffer.clear();
    }
    Ok(item)
}

fn to_record(item: FeedItem) -> Result<InputRecord> {
    let identity = item
        .id
        .or(item.link.clone())
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            Error::new(
                "upstream_response",
                "RSS or Atom item has no stable ID or link",
            )
        })?;
    let payload = json!({
        "id": identity,
        "link": item.link,
        "title": item.title,
        "summary": item.summary,
        "content": item.content,
        "published": item.published,
        "updated": item.updated,
    });
    let occurred_at = item
        .updated
        .as_deref()
        .or(item.published.as_deref())
        .and_then(parse_date);
    Ok(InputRecord {
        external_id: format!("{}:{}", digest_json(&identity), digest_json(&payload)),
        kind: Kind::Resource,
        data_type: "feed.item.v1".into(),
        occurred_at,
        payload,
        attributes: Default::default(),
    })
}

fn parse_date(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|date| date.with_timezone(&Utc))
        .or_else(|| {
            DateTime::parse_from_rfc2822(value)
                .ok()
                .map(|date| date.with_timezone(&Utc))
        })
}

fn is_name(actual: &[u8], expected: &[u8]) -> bool {
    actual.eq_ignore_ascii_case(expected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rss_and_keeps_changed_versions_distinct() {
        let body = br#"<?xml version="1.0"?><rss><channel><item><guid>one</guid><title>Hello</title><link>https://example.test/one</link><pubDate>Mon, 30 Nov 2026 12:00:00 +0000</pubDate></item></channel></rss>"#;
        let records = parse_feed(body).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].data_type, "feed.item.v1");
        assert_eq!(
            records[0].occurred_at.unwrap().to_rfc3339(),
            "2026-11-30T12:00:00+00:00"
        );

        let changed = br#"<?xml version="1.0"?><feed><entry><id>one</id><title>Changed</title><link href="https://example.test/one"/><updated>2026-11-30T12:00:00Z</updated></entry></feed>"#;
        let changed_records = parse_feed(changed).unwrap();
        assert_ne!(records[0].external_id, changed_records[0].external_id);
    }
}
