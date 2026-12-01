use crate::model::digest_json;
use crate::{ComponentConfig, Error, InputRecord, Kind, Result, Source, SourceContext, SourceExit};
use async_trait::async_trait;
use mysql_async::prelude::Queryable;
use mysql_async::{Opts, OptsBuilder, Pool, Row, SslOpts, TxOpts, Value};
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    connection: String,
    database: String,
    table: String,
    key_column: String,
    page_size: Option<u16>,
}

struct MySqlSnapshot {
    pool: Pool,
    select: String,
    key_column: String,
    page_size: u16,
}

fn identifier(name: &str) -> Result<String> {
    if name.is_empty() || name.len() > 64 || name.contains('\0') {
        return Err(Error::config("Invalid MySQL identifier"));
    }
    Ok(format!("`{}`", name.replace('`', "``")))
}

pub(super) fn create(config: &ComponentConfig) -> Result<Box<dyn Source>> {
    let options: Options = config.options()?;
    let connection = crate::config::resolve_secret(&options.connection)?;
    let opts = Opts::from_url(&connection)
        .map_err(|_| Error::config("Invalid MySQL connection settings"))?;
    let host = opts.ip_or_hostname();
    let local = host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || (host.starts_with('[') && host.ends_with(']') && &host[1..host.len() - 1] == "::1");
    let opts: Opts = if local {
        OptsBuilder::from_opts(opts).into()
    } else {
        OptsBuilder::from_opts(opts)
            .ssl_opts(SslOpts::default())
            .into()
    };
    let page_size = options.page_size.unwrap_or(128);
    if !(1..=1000).contains(&page_size) {
        return Err(Error::config("MySQL page_size must be between 1 and 1000"));
    }
    let select = format!(
        "SELECT * FROM {}.{} ORDER BY {} LIMIT {{limit}} OFFSET {{offset}}",
        identifier(&options.database)?,
        identifier(&options.table)?,
        identifier(&options.key_column)?,
    );
    Ok(Box::new(MySqlSnapshot {
        pool: Pool::new(opts),
        select,
        key_column: options.key_column,
        page_size,
    }))
}

fn mysql_error(error: mysql_async::Error) -> Error {
    match error {
        mysql_async::Error::Server(server)
            if matches!(server.code, 1044 | 1045 | 1142 | 1143 | 1146) =>
        {
            Error::new("mysql_access", "MySQL access or table permission denied")
        }
        mysql_async::Error::Io(_) | mysql_async::Error::Driver(_) => {
            Error::new("upstream_unavailable", "MySQL connection is unavailable")
        }
        _ => Error::new("mysql_snapshot", "MySQL snapshot query failed"),
    }
}

#[async_trait]
impl Source for MySqlSnapshot {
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

impl MySqlSnapshot {
    async fn scan(&self, context: &SourceContext) -> Result<()> {
        let mut connection = self.pool.get_conn().await.map_err(mysql_error)?;
        let mut tx_options = TxOpts::new();
        tx_options.with_consistent_snapshot(true);
        tx_options.with_isolation_level(mysql_async::IsolationLevel::RepeatableRead);
        tx_options.with_readonly(true);
        let mut transaction = connection
            .start_transaction(tx_options)
            .await
            .map_err(mysql_error)?;
        let mut offset = 0_u64;
        let mut previous = None;
        loop {
            let query = self
                .select
                .replace("{limit}", &self.page_size.to_string())
                .replace("{offset}", &offset.to_string());
            let rows: Vec<Row> = transaction
                .query_iter(query)
                .await
                .map_err(mysql_error)?
                .collect_and_drop()
                .await
                .map_err(mysql_error)?;
            let count = rows.len();
            for row in rows {
                let payload = row_to_json(row)?;
                let key = payload
                    .get(&self.key_column)
                    .filter(|key| key.is_string() || key.is_i64() || key.is_u64())
                    .ok_or_else(|| {
                        Error::new(
                            "mysql_snapshot",
                            "MySQL snapshot key is not a string or integer",
                        )
                    })?;
                let id = digest_json(key);
                if previous.as_ref() == Some(&id) {
                    return Err(Error::new(
                        "mysql_snapshot",
                        "MySQL snapshot key is not unique",
                    ));
                }
                context
                    .accept(
                        InputRecord {
                            external_id: format!("{id}:{}", digest_json(&payload)),
                            kind: Kind::Snapshot,
                            data_type: "mysql.row.v1".into(),
                            occurred_at: None,
                            payload,
                            attributes: Default::default(),
                        },
                        None,
                    )
                    .await?;
                previous = Some(id);
            }
            if count < self.page_size as usize {
                break;
            }
            offset = offset.saturating_add(self.page_size as u64);
        }
        transaction.commit().await.map_err(mysql_error)?;
        context.report(None)
    }
}

fn row_to_json(row: Row) -> Result<JsonValue> {
    let columns = row.columns().to_vec();
    let values = row.unwrap();
    let mut payload = serde_json::Map::new();
    for (column, value) in columns.iter().zip(values) {
        payload.insert(column.name_str().to_string(), mysql_value(value));
    }
    Ok(JsonValue::Object(payload))
}

fn mysql_value(value: Value) -> JsonValue {
    match value {
        Value::NULL => JsonValue::Null,
        Value::Bytes(bytes) => match String::from_utf8(bytes.clone()) {
            Ok(text) => JsonValue::String(text),
            Err(_) => {
                json!({"base64": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)})
            }
        },
        Value::Int(value) => json!(value),
        Value::UInt(value) => json!(value),
        Value::Float(value) => json!(value),
        Value::Double(value) => json!(value),
        Value::Date(year, month, day, hour, minute, second, micros) => {
            json!(format!(
                "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{micros:06}Z"
            ))
        }
        Value::Time(negative, days, hours, minutes, seconds, micros) => {
            let sign = if negative { "-" } else { "" };
            json!(format!(
                "{sign}{days} {hours:02}:{minutes:02}:{seconds:02}.{micros:06}"
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_mysql_values_without_losing_binary_data() {
        assert_eq!(mysql_value(Value::Int(-3)), json!(-3));
        assert_eq!(mysql_value(Value::Bytes(b"hello".to_vec())), json!("hello"));
        assert_eq!(
            mysql_value(Value::Bytes(vec![0xff])),
            json!({"base64":"/w=="})
        );
    }
}
