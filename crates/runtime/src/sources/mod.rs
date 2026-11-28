mod github;
mod gmail;
mod http;
mod jetstream;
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
