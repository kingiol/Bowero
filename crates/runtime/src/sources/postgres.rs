use super::http;
use crate::{
    ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit,
    model::digest_json,
};
use async_trait::async_trait;
use futures_util::TryStreamExt;
use serde::Deserialize;
use serde_json::Value;
use std::{net::IpAddr, sync::Arc, time::Duration};
use tokio_postgres::{
    Config, IsolationLevel,
    config::{Host, SslMode},
    types::ToSql,
};
use tokio_postgres_rustls::MakeRustlsConnect;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    connection: String,
    schema: String,
    table: String,
    key_column: String,
    page_size: Option<u16>,
}

struct PostgresSnapshot {
    connection: Config,
    select: String,
    key_column: String,
    page_size: u16,
}

fn identifier(name: &str) -> Result<String> {
    if name.is_empty() || name.len() > 63 || name.contains('\0') {
        return Err(Error::config("Invalid PostgreSQL identifier"));
    }
    Ok(format!("\"{}\"", name.replace('"', "\"\"")))
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    let mut connection: Config = crate::config::resolve_secret(&options.connection)?
        .parse()
        .map_err(|_| Error::config("Invalid PostgreSQL connection settings"))?;
    let locally_bound = connection.get_hosts().iter().all(|host| match host {
        Host::Unix(_) => true,
        Host::Tcp(name) => {
            name == "localhost" || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
        }
    }) && connection.get_hostaddrs().iter().all(IpAddr::is_loopback);
    if !locally_bound {
        connection.ssl_mode(SslMode::Require);
    }
    connection.connect_timeout(Duration::from_secs(10));
    let page_size = options.page_size.unwrap_or(128);
    if !(1..=1000).contains(&page_size) {
        return Err(Error::config(
            "PostgreSQL page_size must be between 1 and 1000",
        ));
    }
    let select = format!(
        "DECLARE bowero_snapshot NO SCROLL CURSOR FOR SELECT to_jsonb(source_row) FROM {}.{} AS source_row ORDER BY source_row.{}",
        identifier(&options.schema)?,
        identifier(&options.table)?,
        identifier(&options.key_column)?,
    );
    Ok(Box::new(PostgresSnapshot {
        connection,
        select,
        key_column: options.key_column,
        page_size,
    }))
}

fn postgres_error(error: tokio_postgres::Error) -> Error {
    match error.code().map(|code| code.code()) {
        Some("42501" | "28P01" | "28000") => {
            Error::new("postgres_access", "PostgreSQL access denied")
        }
        Some(_) => Error::new("postgres_snapshot", "PostgreSQL snapshot query failed"),
        None if error.is_closed() => http::unavailable(),
        None => Error::new(
            "postgres_snapshot",
            "PostgreSQL connection or row decoding failed",
        ),
    }
}

#[async_trait]
impl Source for PostgresSnapshot {
    fn finite(&self) -> bool {
        true
    }

    async fn run(&mut self, context: &SourceContext) -> Result<SourceExit> {
        tokio::select! {
            _ = context.cancellation().cancelled() => Ok(SourceExit::Stopped),
            result = self.scan(context) => result.map(|()| SourceExit::Finished),
        }
    }
}

impl PostgresSnapshot {
    async fn scan(&self, context: &SourceContext) -> Result<()> {
        let mut roots = rustls::RootCertStore::empty();
        roots.add_parsable_certificates(
            rustls_native_certs::load_native_certs().unwrap_or_default(),
        );
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|_| Error::config("Could not configure PostgreSQL TLS"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let (mut client, connection) = self
            .connection
            .connect(MakeRustlsConnect::new(tls))
            .await
            .map_err(postgres_error)?;
        tokio::spawn(connection);
        let transaction = client
            .build_transaction()
            .read_only(true)
            .isolation_level(IsolationLevel::RepeatableRead)
            .start()
            .await
            .map_err(postgres_error)?;
        transaction
            .batch_execute("SET LOCAL statement_timeout = '30s'")
            .await
            .map_err(postgres_error)?;
        transaction
            .batch_execute(&self.select)
            .await
            .map_err(postgres_error)?;
        let fetch = format!("FETCH FORWARD {} FROM bowero_snapshot", self.page_size);
        let mut previous = None;
        loop {
            let rows = transaction
                .query_raw(&fetch, std::iter::empty::<&(dyn ToSql + Sync)>())
                .await
                .map_err(postgres_error)?;
            tokio::pin!(rows);
            let mut count = 0;
            while let Some(row) = rows.try_next().await.map_err(postgres_error)? {
                let payload: Value = row.try_get(0).map_err(postgres_error)?;
                let key = payload
                    .get(&self.key_column)
                    .filter(|key| key.is_string() || key.is_i64() || key.is_u64())
                    .ok_or_else(|| {
                        Error::new(
                            "postgres_snapshot",
                            "PostgreSQL snapshot key is not a string or integer",
                        )
                    })?;
                let id = digest_json(key);
                if previous.as_ref() == Some(&id) {
                    return Err(Error::new(
                        "postgres_snapshot",
                        "PostgreSQL snapshot key is not unique",
                    ));
                }
                let external_id = format!("{id}:{}", digest_json(&payload));
                context
                    .accept(
                        InputRecord {
                            external_id,
                            kind: Kind::Snapshot,
                            data_type: "postgres.row.v1".into(),
                            occurred_at: None,
                            payload,
                            attributes: Default::default(),
                        },
                        None,
                    )
                    .await?;
                previous = Some(id);
                count += 1;
            }
            if count < self.page_size {
                break;
            }
        }
        transaction.commit().await.map_err(postgres_error)?;
        context.report(None)
    }
}
