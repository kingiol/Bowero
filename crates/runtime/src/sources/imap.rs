use super::http;
use crate::{
    ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit,
    model::digest_json,
};
use async_imap::{Client, Session, types::Uid};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use futures_util::TryStreamExt;
use mailparse::{MailHeaderMap, parse_mail};
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpStream, time::timeout};
use tokio_rustls::TlsConnector;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    host: String,
    username: String,
    password: String,
    #[serde(default = "default_port")]
    port: u16,
    #[serde(default = "default_mailbox")]
    mailbox: String,
    #[serde(default = "default_interval")]
    poll_interval_seconds: u64,
    #[serde(default = "default_timeout")]
    timeout_seconds: u64,
}

fn default_port() -> u16 {
    993
}
fn default_mailbox() -> String {
    "INBOX".into()
}
fn default_interval() -> u64 {
    60
}
fn default_timeout() -> u64 {
    30
}

struct ImapSource {
    host: String,
    username: String,
    password: String,
    port: u16,
    mailbox: String,
    interval: Duration,
    timeout: Duration,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Cursor {
    uid_validity: u32,
    last_uid: u32,
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    if options.host.trim().is_empty()
        || options.username.trim().is_empty()
        || options.mailbox.trim().is_empty()
        || options.port == 0
        || !(1..=86_400).contains(&options.poll_interval_seconds)
        || !(1..=90).contains(&options.timeout_seconds)
    {
        return Err(Error::config(
            "IMAP requires a host, username, mailbox and valid intervals",
        ));
    }
    let password = crate::config::resolve_secret(&options.password)?;
    if password.is_empty() {
        return Err(Error::config("IMAP requires a non-empty password"));
    }
    Ok(Box::new(ImapSource {
        host: options.host,
        username: options.username,
        password,
        port: options.port,
        mailbox: options.mailbox,
        interval: Duration::from_secs(options.poll_interval_seconds),
        timeout: Duration::from_secs(options.timeout_seconds),
    }))
}

#[async_trait]
impl Source for ImapSource {
    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        while !context.cancellation().is_cancelled() {
            context.wait_for_capacity().await?;
            match self.sync(context).await {
                Ok(()) => context.report(None)?,
                Err(error)
                    if error.code == "upstream_unavailable"
                        || error.code == "upstream_response" =>
                {
                    context.report(Some(error.code))?;
                }
                Err(error) => return Err(error),
            }
            context.wait(self.interval).await;
        }
        Ok(SourceExit::Stopped)
    }
}

impl ImapSource {
    async fn sync(&self, context: &SourceContext) -> Result<()> {
        let mut session = self.connect().await?;
        let mailbox = session
            .examine(&self.mailbox)
            .await
            .map_err(|_| Error::new("imap_access", "IMAP mailbox could not be opened"))?;
        let uid_validity = mailbox
            .uid_validity
            .ok_or_else(|| Error::new("imap_response", "IMAP mailbox has no UIDVALIDITY"))?;
        let saved = context
            .cursor()?
            .and_then(|value| serde_json::from_value::<Cursor>(value).ok())
            .filter(|cursor| cursor.uid_validity == uid_validity)
            .unwrap_or(Cursor {
                uid_validity,
                last_uid: 0,
            });
        let query = if saved.last_uid == 0 {
            "ALL".to_owned()
        } else {
            format!("UID {}:*", saved.last_uid.saturating_add(1))
        };
        let mut uids: Vec<Uid> = session
            .uid_search(query)
            .await
            .map_err(|_| Error::new("imap_response", "IMAP search failed"))?
            .into_iter()
            .filter(|uid| *uid > saved.last_uid)
            .collect();
        uids.sort_unstable();
        let mut cursor = saved.clone();
        for uid in uids {
            if context.cancellation().is_cancelled() {
                return Ok(());
            }
            let mut messages = session
                .uid_fetch(uid.to_string(), "UID RFC822")
                .await
                .map_err(|_| Error::new("imap_response", "IMAP message fetch failed"))?;
            while let Some(fetch) = messages
                .try_next()
                .await
                .map_err(|_| Error::new("imap_response", "IMAP message fetch failed"))?
            {
                let message_uid = fetch.uid.unwrap_or(uid);
                let body = fetch
                    .body()
                    .ok_or_else(|| Error::new("imap_response", "IMAP message has no body"))?;
                let record = parse_message(&self.mailbox, uid_validity, message_uid, body)?;
                cursor.last_uid = message_uid;
                let checkpoint =
                    serde_json::to_value(&cursor).map_err(|_| Error::state("cursor"))?;
                context.accept(record, Some(&checkpoint)).await?;
            }
        }
        if cursor.last_uid != saved.last_uid {
            context
                .checkpoint(&serde_json::to_value(cursor).map_err(|_| Error::state("cursor"))?)?;
        }
        session
            .logout()
            .await
            .map_err(|_| Error::new("imap_access", "IMAP logout failed"))?;
        Ok(())
    }

    async fn connect(&self) -> Result<Session<tokio_rustls::client::TlsStream<TcpStream>>> {
        let address = format!("{}:{}", self.host, self.port);
        let tcp = timeout(self.timeout, TcpStream::connect(address))
            .await
            .map_err(|_| http::unavailable())?
            .map_err(|_| http::unavailable())?;
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(
            rustls_native_certs::load_native_certs().unwrap_or_default(),
        );
        let config =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .map_err(|_| Error::config("Could not configure IMAP TLS"))?
                .with_root_certificates(roots)
                .with_no_client_auth();
        let name = ServerName::try_from(self.host.clone())
            .map_err(|_| Error::config("Invalid IMAP host name"))?;
        let tls = TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .map_err(|_| http::unavailable())?;
        let mut client = Client::new(tls);
        client
            .read_response()
            .await
            .map_err(|_| http::unavailable())?
            .ok_or_else(http::unavailable)?;
        client
            .login(&self.username, &self.password)
            .await
            .map_err(|_| Error::new("imap_auth", "IMAP authentication failed"))
    }
}

fn parse_message(mailbox: &str, uid_validity: u32, uid: Uid, body: &[u8]) -> Result<InputRecord> {
    let parsed = parse_mail(body)
        .map_err(|_| Error::new("imap_response", "IMAP message MIME is invalid"))?;
    let message_id = parsed.headers.get_first_value("Message-ID");
    let subject = parsed.headers.get_first_value("Subject");
    let from = parsed.headers.get_first_value("From");
    let to = parsed.headers.get_first_value("To");
    let date = parsed.headers.get_first_value("Date");
    let text = parsed.get_body().unwrap_or_default();
    let identity = message_id
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| format!("uid:{uid_validity}:{uid}"));
    let payload = json!({
        "mailbox": mailbox, "uid_validity": uid_validity, "uid": uid,
        "message_id": message_id, "subject": subject, "from": from,
        "to": to, "date": date, "text": text,
    });
    let external_id = format!("{}:{}", digest_json(&identity), digest_json(&payload));
    Ok(InputRecord {
        external_id,
        kind: Kind::Resource,
        data_type: "communication.email.v1".into(),
        occurred_at: date.as_deref().and_then(parse_date),
        payload,
        attributes: Default::default(),
    })
}

fn parse_date(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc2822(value)
        .ok()
        .map(|date| date.with_timezone(&Utc))
        .or_else(|| {
            DateTime::parse_from_rfc3339(value)
                .ok()
                .map(|date| date.with_timezone(&Utc))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_message_and_uses_message_id_for_identity() {
        let raw = b"Message-ID: <one@example.test>\r\nSubject: Hello\r\nDate: Mon, 30 Nov 2026 12:00:00 +0000\r\n\r\nBody";
        let record = parse_message("INBOX", 7, 3, raw).unwrap();
        assert_eq!(record.data_type, "communication.email.v1");
        assert_eq!(
            record.occurred_at.unwrap().to_rfc3339(),
            "2026-11-30T12:00:00+00:00"
        );
        assert_eq!(record.payload["message_id"], "<one@example.test>");
    }
}
