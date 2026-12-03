mod discord;
mod github;
mod gitlab;
mod gmail;
mod google_calendar;
mod google_oauth;
mod http;
mod http_json;
mod imap;
mod jetstream;
mod mysql;
mod postgres;
mod redis;
mod rss;
mod s3;
mod slack;
mod telegram;
mod webhook;

use crate::Registry;

pub(crate) fn register(registry: &mut Registry) {
    registry
        .register_source("gmail", gmail::create)
        .expect("unique built-in type");
    registry
        .register_source("nats_jetstream", jetstream::create)
        .expect("unique built-in type");
    registry
        .register_source("github_issues", github::create)
        .expect("unique built-in type");
    registry
        .register_source("telegram_bot", telegram::create)
        .expect("unique built-in type");
    registry
        .register_source("http_webhook", webhook::create)
        .expect("unique built-in type");
}

pub(crate) fn official_source(
    kind: String,
    spec: crate::config::Spec,
) -> crate::Result<Box<dyn crate::Source>> {
    let mut registry = Registry::default();
    registry.register_source("http_json_poller", http_json::create)?;
    registry.register_source("imap", imap::create)?;
    registry.register_source("discord", discord::create)?;
    registry.register_source("gitlab_issues", gitlab::create)?;
    registry.register_source("mysql_snapshot", mysql::create)?;
    registry.register_source("redis_streams", redis::create)?;
    registry.register_source("slack_messages", slack::create)?;
    registry.register_source("google_calendar", google_calendar::create)?;
    registry.register_source("postgres_snapshot", postgres::create)?;
    registry.register_source("rss_atom", rss::create)?;
    registry.register_source("s3_jsonl", s3::create)?;
    registry.source(kind, spec, std::path::Path::new("."))
}
