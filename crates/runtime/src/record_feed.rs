use crate::{
    DataRecord, Error, Result,
    components::{lock_sqlite_output, open_record_store},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_PAGE_BYTES: usize = 3 * 1024 * 1024;

#[derive(Clone)]
pub struct RecordFeed {
    path: PathBuf,
    pipeline: String,
}

#[derive(Serialize)]
pub struct RecordPage {
    pub records: Vec<DataRecord>,
    pub next_cursor: Option<String>,
}

impl RecordFeed {
    pub(crate) fn open(path: &Path, pipeline: &str) -> Result<Self> {
        let _output_lock = lock_sqlite_output(path)?;
        let mut db = open_record_store(path)?;
        let transaction = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(Error::state)?;
        transaction
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS bowero_feed_meta (
                pipeline TEXT PRIMARY KEY, generation TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS bowero_feed (
                seq INTEGER PRIMARY KEY AUTOINCREMENT, record_id TEXT NOT NULL UNIQUE
            );",
            )
            .map_err(Error::state)?;
        let owner: Option<String> = transaction
            .query_row("SELECT pipeline FROM bowero_feed_meta LIMIT 1", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(Error::state)?;
        if owner.as_deref().is_some_and(|owner| owner != pipeline) {
            return Err(Error::config(
                "SQLite record feed belongs to another Pipeline",
            ));
        }
        if owner.is_none() {
            transaction
                .execute(
                    "INSERT INTO bowero_feed_meta VALUES (?1, lower(hex(randomblob(16))))",
                    [pipeline],
                )
                .map_err(Error::state)?;
            transaction.execute(
                "INSERT INTO bowero_feed (record_id)
                 SELECT id FROM records WHERE json_extract(record_json, '$.pipeline_id') = ?1 ORDER BY rowid",
                [pipeline],
            ).map_err(Error::state)?;
        }
        transaction.execute_batch(
            "CREATE TRIGGER IF NOT EXISTS bowero_feed_append AFTER INSERT ON records
             WHEN json_extract(NEW.record_json, '$.pipeline_id') = (SELECT pipeline FROM bowero_feed_meta LIMIT 1)
             BEGIN INSERT INTO bowero_feed (record_id) VALUES (NEW.id); END;
             CREATE TRIGGER IF NOT EXISTS bowero_feed_delete AFTER DELETE ON records
             BEGIN DELETE FROM bowero_feed WHERE record_id = OLD.id; END;",
        ).map_err(Error::state)?;
        transaction.commit().map_err(Error::state)?;
        Ok(Self {
            path: path.into(),
            pipeline: pipeline.into(),
        })
    }

    pub fn page(&self, cursor: Option<&str>, limit: usize) -> Result<RecordPage> {
        if !(1..=100).contains(&limit) {
            return Err(Error::config("Record page limit must be between 1 and 100"));
        }
        let before = cursor.map(parse_cursor).transpose()?;
        let mut db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(Error::state)?;
        db.busy_timeout(Duration::from_secs(2))
            .map_err(Error::state)?;
        let transaction = db.transaction().map_err(Error::state)?;
        let generation: String = transaction
            .query_row(
                "SELECT generation FROM bowero_feed_meta WHERE pipeline = ?1",
                [&self.pipeline],
                |row| row.get(0),
            )
            .optional()
            .map_err(Error::state)?
            .ok_or_else(reset)?;
        let start = match before {
            None => 0,
            Some((expected, seq, record_id)) => {
                let present = expected == generation
                    && transaction
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM bowero_feed WHERE seq = ?1 AND record_id = ?2)",
                            (seq, record_id),
                            |row| row.get::<_, bool>(0),
                        )
                        .map_err(Error::state)?;
                if !present {
                    return Err(reset());
                }
                seq
            }
        };
        let mut statement = transaction
            .prepare(
                "SELECT feed.seq, record.record_json FROM bowero_feed feed
             JOIN records record ON record.id = feed.record_id
             WHERE feed.seq > ?1 ORDER BY feed.seq LIMIT ?2",
            )
            .map_err(Error::state)?;
        let mut rows = statement
            .query((start, limit as i64))
            .map_err(Error::state)?;
        let mut records = Vec::new();
        let mut last = start;
        let mut bytes = 0;
        while let Some(row) = rows.next().map_err(Error::state)? {
            let raw: String = row.get(1).map_err(Error::state)?;
            bytes += raw.len();
            if bytes > MAX_PAGE_BYTES {
                if records.is_empty() {
                    return Err(Error::new(
                        "record_too_large",
                        "Record exceeds the feed page size",
                    ));
                }
                break;
            }
            let record: DataRecord = serde_json::from_str(&raw).map_err(Error::state)?;
            if record.pipeline_id != self.pipeline {
                return Err(Error::new(
                    "record_feed_invalid",
                    "Unexpected Pipeline in record store",
                ));
            }
            records.push(record);
            last = row.get(0).map_err(Error::state)?;
        }
        let next_cursor = records
            .last()
            .map(|record| format!("{generation}.{last}.{}", record.id))
            .or_else(|| cursor.map(str::to_owned));
        Ok(RecordPage {
            records,
            next_cursor,
        })
    }
}

fn parse_cursor(cursor: &str) -> Result<(&str, i64, &str)> {
    if cursor.len() <= 117
        && let Some((generation, raw)) = cursor.split_once('.')
        && let Some((sequence, record_id)) = raw.split_once('.')
        && generation.len() == 32
        && generation.bytes().all(|byte| byte.is_ascii_hexdigit())
        && record_id.len() == 64
        && record_id.bytes().all(|byte| byte.is_ascii_hexdigit())
        && let Ok(seq) = sequence.parse::<i64>()
        && seq > 0
    {
        return Ok((generation, seq, record_id));
    }
    Err(Error::config("Invalid record cursor"))
}

fn reset() -> Error {
    Error::new(
        "record_cursor_expired",
        "Restart record synchronization without a cursor",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InputRecord, Kind};

    fn insert(db: &Connection, pipeline: &str, value: &str) -> String {
        let record = DataRecord::from_input(
            pipeline,
            "example",
            "test",
            InputRecord {
                external_id: value.into(),
                kind: Kind::Snapshot,
                data_type: "example.item".into(),
                occurred_at: None,
                payload: serde_json::json!(value),
                attributes: Default::default(),
            },
        );
        db.execute(
            "INSERT INTO records VALUES (?1, 'example', 'snapshot', 'example.item', '', ?2)",
            (&record.id, serde_json::to_string(&record).unwrap()),
        )
        .unwrap();
        record.id
    }

    #[test]
    fn feed_backfills_its_pipeline_and_keeps_cursors_across_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("records.db");
        let db = open_record_store(&path).unwrap();
        let first = insert(&db, "selected", "first");
        insert(&db, "other", "private");
        let feed = RecordFeed::open(&path, "selected").unwrap();
        let page = feed.page(None, 1).unwrap();
        assert_eq!(page.records[0].id, first);
        let cursor = page.next_cursor.as_deref();

        insert(&db, "other", "also private");
        let second = insert(&db, "selected", "second");
        let reopened = RecordFeed::open(&path, "selected").unwrap();
        assert!(RecordFeed::open(&path, "other").is_err());
        let next = reopened.page(cursor, 50).unwrap();
        assert_eq!(
            next.records.iter().map(|r| &r.id).collect::<Vec<_>>(),
            [&second]
        );
        db.execute("DELETE FROM records WHERE id = ?1", [&first])
            .unwrap();
        assert_eq!(
            reopened.page(cursor, 50).err().unwrap().code,
            "record_cursor_expired"
        );
    }
}
