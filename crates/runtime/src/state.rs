use crate::model::digest_json;
use crate::{DataRecord, Error, Result};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs::{DirBuilder, File, OpenOptions},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
    sync::{Mutex, MutexGuard},
};
use tokio::sync::Notify;

pub(crate) const RECORD_LIMIT: usize = 1024 * 1024;
const SQLITE_OPTIONS: &str =
    "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;";

#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub records: i64,
    pub bytes: i64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            records: 10_000,
            bytes: 256 * 1024 * 1024,
        }
    }
}

pub(crate) fn private_dirs(path: &Path) -> std::io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

pub(crate) fn private_file(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
}

pub(crate) fn sqlite(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch(SQLITE_OPTIONS)?;
    Ok(db)
}

pub(crate) struct State {
    // Close SQLite before releasing the directory lock.
    db: Mutex<Connection>,
    _lock: StateLock,
    pub changed: Notify,
    limits: Limits,
}

struct StateLock(File);

impl Drop for StateLock {
    fn drop(&mut self) {
        // A fork or duplicated descriptor can keep the lock alive after close.
        let _ = self.0.unlock();
    }
}

#[derive(Default, Serialize)]
pub struct SinkStatus {
    pub pending: i64,
    pub delivered: i64,
    pub needs_attention: i64,
    pub error_code: Option<String>,
    pub attention_delivery_id: Option<String>,
}

#[derive(Default, Serialize)]
pub struct SourceStatus {
    pub last_accepted_at: Option<String>,
    pub error_code: Option<String>,
    pub filtered: i64,
}

pub(crate) struct Delivery {
    pub id: String,
    pub record: DataRecord,
    attempts: u32,
}

impl State {
    pub fn open(path: &Path, limits: Limits) -> Result<Self> {
        private_dirs(path).map_err(Error::state)?;
        let lock = private_file(&path.join("runtime.lock")).map_err(Error::state)?;
        lock.try_lock().map_err(|err| match err {
            std::fs::TryLockError::WouldBlock => {
                Error::new("state_locked", "State directory is already in use")
            }
            other => Error::state(other),
        })?;
        let lock = StateLock(lock);
        let db_path = path.join("runtime.db");
        private_file(&db_path).map_err(Error::state)?;
        let mut db = Connection::open(&db_path).map_err(Error::state)?;
        let version: i32 = db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(Error::state)?;
        if !matches!(version, 0 | 1) {
            return Err(Error::new(
                "state_version",
                "Unsupported runtime state version",
            ));
        }
        db.execute_batch(SQLITE_OPTIONS).map_err(Error::state)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS metadata (name TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS sources (
                 id TEXT PRIMARY KEY, cursor TEXT, accepted_at TEXT, error_code TEXT
             );
             CREATE TABLE IF NOT EXISTS records (
                 id TEXT PRIMARY KEY, digest TEXT NOT NULL, body TEXT, size INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS deliveries (
                 id TEXT PRIMARY KEY, record_id TEXT NOT NULL REFERENCES records(id),
                 sink TEXT NOT NULL, status TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0,
                 next_at INTEGER NOT NULL DEFAULT 0, error_code TEXT
             );
             CREATE INDEX IF NOT EXISTS delivery_schedule ON deliveries (sink, status, next_at);
             CREATE INDEX IF NOT EXISTS delivery_record ON deliveries (record_id, status);
             CREATE INDEX IF NOT EXISTS queued_records ON records (size) WHERE body IS NOT NULL;",
        )
        .map_err(Error::state)?;
        if version == 0 {
            let tx = db.transaction().map_err(Error::state)?;
            tx.execute_batch(
                "ALTER TABLE sources ADD COLUMN filtered INTEGER NOT NULL DEFAULT 0;
                 PRAGMA user_version=1;",
            )
            .map_err(Error::state)?;
            tx.commit().map_err(Error::state)?;
        }
        Ok(Self {
            db: Mutex::new(db),
            _lock: lock,
            changed: Notify::new(),
            limits,
        })
    }

    fn db(&self) -> Result<MutexGuard<'_, Connection>> {
        self.db.lock().map_err(Error::state)
    }

    pub fn configure(&self, fingerprint: &str, binding: &str) -> Result<()> {
        let mut db = self.db()?;
        let tx = db.transaction().map_err(Error::state)?;
        let changed: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM metadata
                WHERE (name='pipeline' AND value!=?1) OR (name='component_binding' AND value!=?2))",
                params![fingerprint, binding],
                |r| r.get(0),
            )
            .map_err(Error::state)?;
        if changed {
            let outstanding: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM deliveries WHERE status != 'delivered')",
                    [],
                    |r| r.get(0),
                )
                .map_err(Error::state)?;
            if outstanding {
                return Err(Error::config(
                    "Drain outstanding deliveries before changing this Pipeline",
                ));
            }
        }
        tx.execute(
            "INSERT INTO metadata VALUES ('pipeline', ?1), ('component_binding', ?2)
             ON CONFLICT(name) DO UPDATE SET value=excluded.value",
            params![fingerprint, binding],
        )
        .map_err(Error::state)?;
        tx.commit().map_err(Error::state)
    }

    pub fn cursor(&self, source: &str) -> Result<Option<Value>> {
        let cursor: Option<String> = self
            .db()?
            .query_row("SELECT cursor FROM sources WHERE id=?1", [source], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()
            .map_err(Error::state)?
            .flatten();
        cursor
            .map(|json| serde_json::from_str(&json).map_err(Error::state))
            .transpose()
    }

    pub fn checkpoint(&self, source: &str, cursor: &Value) -> Result<()> {
        let db = self.db()?;
        update_cursor(&db, source, cursor)
    }

    pub fn source_error(&self, source: &str, code: Option<&str>) -> Result<()> {
        self.db()?
            .execute(
                "INSERT INTO sources (id,error_code) VALUES (?1,?2)
             ON CONFLICT(id) DO UPDATE SET error_code=excluded.error_code",
                params![source, code],
            )
            .map_err(Error::state)?;
        Ok(())
    }

    pub fn has_capacity(&self) -> Result<bool> {
        let db = self.db()?;
        let (count, bytes) = queued_usage(&db)?;
        Ok(count < self.limits.records && bytes < self.limits.bytes)
    }

    pub fn has_pending(&self) -> Result<bool> {
        self.db()?
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM deliveries WHERE status='pending')",
                [],
                |r| r.get(0),
            )
            .map_err(Error::state)
    }

    pub fn accept(
        &self,
        record: DataRecord,
        digest: &str,
        cursor: Option<&Value>,
        sinks: &[String],
        process: impl FnOnce(DataRecord) -> Result<Option<DataRecord>>,
    ) -> Result<()> {
        let source = record.source.instance_id.clone();
        let id = record.id.clone();
        let mut db = self.db()?;
        let tx = db.transaction().map_err(Error::state)?;
        let existing: Option<String> = tx
            .query_row("SELECT digest FROM records WHERE id=?1", [&id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(Error::state)?;
        let mut filtered = false;
        if let Some(existing) = existing {
            if existing != digest {
                return Err(Error::new(
                    "identity_conflict",
                    "Source record ID already has different content",
                ));
            }
        } else {
            let body = process(record)?
                .map(|record| serde_json::to_string(&record))
                .transpose()
                .map_err(Error::state)?;
            let size = body.as_ref().map_or(0, String::len);
            if size > RECORD_LIMIT {
                return Err(Error::new(
                    "record_too_large",
                    "Record exceeds the size limit",
                ));
            }
            filtered = body.is_none();
            if body.is_some() {
                let (count, bytes) = queued_usage(&tx)?;
                if count >= self.limits.records || bytes + size as i64 > self.limits.bytes {
                    return Err(Error::new("capacity_reached", "Runtime queue is full"));
                }
            }
            tx.execute(
                "INSERT INTO records VALUES (?1,?2,?3,?4)",
                params![id, digest, body, size as i64],
            )
            .map_err(Error::state)?;
            if body.is_some() {
                for sink in sinks {
                    let delivery_id = digest_json(&[&id, sink]);
                    tx.execute(
                        "INSERT INTO deliveries (id,record_id,sink,status) VALUES (?1,?2,?3,'pending')",
                        params![delivery_id, id, sink],
                    ).map_err(Error::state)?;
                }
            }
        }
        if let Some(cursor) = cursor {
            update_cursor(&tx, &source, cursor)?;
        }
        tx.execute(
            "INSERT INTO sources (id,accepted_at,filtered) VALUES (?1,?2,?3)
             ON CONFLICT(id) DO UPDATE SET accepted_at=excluded.accepted_at,error_code=NULL,
             filtered=sources.filtered+excluded.filtered",
            params![source, Utc::now().to_rfc3339(), i64::from(filtered)],
        )
        .map_err(Error::state)?;
        tx.commit().map_err(Error::state)?;
        self.changed.notify_waiters();
        Ok(())
    }

    pub fn next(&self, sink: &str) -> Result<Option<Delivery>> {
        let row: Option<(String, u32, String)> = self
            .db()?
            .query_row(
                "SELECT d.id,d.attempts,r.body FROM deliveries d JOIN records r ON r.id=d.record_id
             WHERE d.sink=?1 AND d.status='pending' AND d.next_at <= ?2
             ORDER BY d.next_at,d.rowid LIMIT 1",
                params![sink, Utc::now().timestamp_millis()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(Error::state)?;
        row.map(|(id, attempts, body)| {
            Ok(Delivery {
                id,
                attempts,
                record: serde_json::from_str(&body).map_err(Error::state)?,
            })
        })
        .transpose()
    }

    pub fn settle(&self, delivery: &Delivery, error: Option<(&str, bool)>) -> Result<()> {
        let mut db = self.db()?;
        let tx = db.transaction().map_err(Error::state)?;
        match error {
            None => {
                tx.execute(
                    "UPDATE deliveries SET status='delivered',error_code=NULL WHERE id=?1",
                    [&delivery.id],
                )
                .map_err(Error::state)?;
                tx.execute(
                    "UPDATE records SET body=NULL,size=0 WHERE id=?1 AND NOT EXISTS
                     (SELECT 1 FROM deliveries WHERE record_id=?1 AND status!='delivered')",
                    [&delivery.record.id],
                )
                .map_err(Error::state)?;
            }
            Some((code, retryable)) => {
                let attempts = delivery.attempts + 1;
                let status = if retryable && attempts < 10 {
                    "pending"
                } else {
                    "needs_attention"
                };
                let delay_ms = (1_i64 << (attempts - 1)).min(60) * 1000;
                tx.execute(
                    "UPDATE deliveries SET status=?1,attempts=?2,next_at=?3,error_code=?4 WHERE id=?5",
                    params![status, attempts, Utc::now().timestamp_millis() + delay_ms, code, delivery.id],
                ).map_err(Error::state)?;
            }
        }
        tx.commit().map_err(Error::state)?;
        self.changed.notify_waiters();
        Ok(())
    }

    pub fn retry(&self, id: &str) -> Result<()> {
        let count = self
            .db()?
            .execute(
                "UPDATE deliveries SET status='pending',attempts=0,next_at=0,error_code=NULL
             WHERE id=?1 AND status='needs_attention'",
                [id],
            )
            .map_err(Error::state)?;
        if count == 0 {
            return Err(Error::new(
                "delivery_not_retryable",
                "No delivery with that ID requires attention",
            ));
        }
        Ok(())
    }

    pub fn source_status(&self, source: &str) -> Result<SourceStatus> {
        self.db()?
            .query_row(
                "SELECT accepted_at,error_code,filtered FROM sources WHERE id=?1",
                [source],
                |r| {
                    Ok(SourceStatus {
                        last_accepted_at: r.get(0)?,
                        error_code: r.get(1)?,
                        filtered: r.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(Error::state)
            .map(Option::unwrap_or_default)
    }

    pub fn sink_status(&self, sink: &str) -> Result<SinkStatus> {
        self.db()?.query_row(
            "SELECT count(*) FILTER(WHERE status='pending'),count(*) FILTER(WHERE status='delivered'),
             count(*) FILTER(WHERE status='needs_attention'),
             (SELECT error_code FROM deliveries WHERE sink=?1 AND status!='delivered'
                AND error_code IS NOT NULL ORDER BY status,rowid LIMIT 1),
             (SELECT id FROM deliveries WHERE sink=?1 AND status='needs_attention' ORDER BY rowid LIMIT 1)
             FROM deliveries WHERE sink=?1",
            [sink],
            |r| Ok(SinkStatus {
                pending: r.get(0)?, delivered: r.get(1)?, needs_attention: r.get(2)?,
                error_code: r.get(3)?, attention_delivery_id: r.get(4)?,
            }),
        ).map_err(Error::state)
    }
}

fn queued_usage(db: &Connection) -> Result<(i64, i64)> {
    db.query_row(
        "SELECT count(*), coalesce(sum(size),0) FROM records WHERE body IS NOT NULL",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .map_err(Error::state)
}

fn update_cursor(db: &Connection, source: &str, cursor: &Value) -> Result<()> {
    db.execute(
        "INSERT INTO sources (id,cursor) VALUES (?1,?2)
         ON CONFLICT(id) DO UPDATE SET cursor=excluded.cursor",
        params![source, cursor.to_string()],
    )
    .map_err(Error::state)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InputRecord, Kind};
    use serde_json::json;
    use std::collections::BTreeMap;

    fn record(external_id: &str) -> DataRecord {
        DataRecord::from_input(
            "pipeline",
            "source",
            "fixture",
            InputRecord {
                external_id: external_id.into(),
                kind: Kind::Event,
                data_type: "fixture.v1".into(),
                occurred_at: None,
                payload: json!({"id":external_id}),
                attributes: BTreeMap::new(),
            },
        )
    }

    #[test]
    fn acceptance_and_checkpoint_roll_back_together() {
        let root = tempfile::tempdir().unwrap();
        let names = ["archive".to_owned(), "database".to_owned()];
        let state = State::open(root.path(), Limits::default()).unwrap();
        state
            .db()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER reject_delivery BEFORE INSERT ON deliveries
             BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END;",
            )
            .unwrap();
        let err = state
            .accept(record("first"), "digest", Some(&json!(1)), &names, |r| {
                Ok(Some(r))
            })
            .unwrap_err();
        assert_eq!(err.code, "state_io");
        assert_eq!(state.cursor("source").unwrap(), None);
        assert_eq!(state.sink_status("archive").unwrap().pending, 0);
        state
            .db()
            .unwrap()
            .execute_batch("DROP TRIGGER reject_delivery")
            .unwrap();
        state
            .accept(record("first"), "digest", Some(&json!(1)), &names, |r| {
                Ok(Some(r))
            })
            .unwrap();
        drop(state);

        let reopened = State::open(root.path(), Limits::default()).unwrap();
        reopened
            .accept(record("first"), "digest", Some(&json!(1)), &names, |_| {
                panic!("replay must not run the Processor again")
            })
            .unwrap();
        assert_eq!(reopened.cursor("source").unwrap(), Some(json!(1)));
        assert_eq!(reopened.sink_status("archive").unwrap().pending, 1);
        assert_eq!(reopened.sink_status("database").unwrap().pending, 1);
        assert_eq!(
            reopened
                .accept(record("first"), "changed", None, &names, |r| Ok(Some(r)))
                .unwrap_err()
                .code,
            "identity_conflict"
        );
    }

    #[test]
    fn closing_state_releases_the_lock_even_with_a_duplicated_descriptor() {
        let root = tempfile::tempdir().unwrap();
        let state = State::open(root.path(), Limits::default()).unwrap();
        let duplicate = state._lock.0.try_clone().unwrap();
        drop(state);
        let reopened = State::open(root.path(), Limits::default()).unwrap();
        drop(duplicate);
        assert_eq!(reopened.cursor("source").unwrap(), None);
    }

    #[test]
    fn capacity_releases_only_after_every_sink_has_committed() {
        let root = tempfile::tempdir().unwrap();
        let names = ["archive".to_owned(), "database".to_owned()];
        let state = State::open(
            root.path(),
            Limits {
                records: 1,
                bytes: 4096,
            },
        )
        .unwrap();
        state
            .accept(record("first"), "first", Some(&json!(1)), &names, |r| {
                Ok(Some(r))
            })
            .unwrap();
        let archive = state.next("archive").unwrap().unwrap();
        let database = state.next("database").unwrap().unwrap();
        state
            .settle(&archive, Some(("disk_failure", false)))
            .unwrap();
        state.settle(&database, None).unwrap();
        let full = state
            .accept(record("second"), "second", Some(&json!(2)), &names, |r| {
                Ok(Some(r))
            })
            .unwrap_err();
        assert_eq!(full.code, "capacity_reached");
        assert_eq!(state.cursor("source").unwrap(), Some(json!(1)));
        assert_eq!(state.sink_status("archive").unwrap().needs_attention, 1);

        state.retry(&archive.id).unwrap();
        state
            .settle(&state.next("archive").unwrap().unwrap(), None)
            .unwrap();
        assert!(state.next("database").unwrap().is_none());
        state
            .accept(record("second"), "second", Some(&json!(2)), &names, |r| {
                Ok(Some(r))
            })
            .unwrap();
        assert_eq!(state.cursor("source").unwrap(), Some(json!(2)));
        assert_eq!(state.sink_status("database").unwrap().delivered, 1);
    }
}

#[cfg(test)]
mod process_tests {
    use super::*;
    use crate::{InputRecord, Kind};
    use serde_json::json;
    use std::{
        collections::BTreeMap,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    #[test]
    fn child_acceptance_probe() {
        let Some(dir) = std::env::var_os("BOWERO_TEST_STATE_DIRECTORY") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let state = State::open(&dir, Limits::default()).unwrap();
        if std::env::var("BOWERO_TEST_COMMIT_POINT").unwrap() == "after" {
            let input = InputRecord {
                external_id: "fixture".into(),
                kind: Kind::Event,
                data_type: "test.v1".into(),
                occurred_at: None,
                payload: json!({"test":true}),
                attributes: BTreeMap::new(),
            };
            state
                .accept(
                    DataRecord::from_input("test", "source", "fixture", input),
                    "digest",
                    Some(&json!(1)),
                    &["db".into()],
                    |record| Ok(Some(record)),
                )
                .unwrap();
        }
        std::fs::write(dir.join("probe-ready"), b"").unwrap();
        loop {
            std::thread::park();
        }
    }

    #[test]
    fn abrupt_exit_before_acceptance_and_after_commit_preserves_the_boundary() {
        for point in ["before", "after"] {
            let dir = tempfile::tempdir().unwrap();
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "state::process_tests::child_acceptance_probe"])
                .env("BOWERO_TEST_STATE_DIRECTORY", dir.path())
                .env("BOWERO_TEST_COMMIT_POINT", point)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !dir.path().join("probe-ready").exists() {
                if child.try_wait().unwrap().is_some() || Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("state subprocess did not reach {point} boundary");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            child.kill().unwrap();
            child.wait().unwrap();
            let state = State::open(dir.path(), Limits::default()).unwrap();
            match point {
                "before" => {
                    assert_eq!(state.cursor("source").unwrap(), None);
                    assert!(state.next("db").unwrap().is_none());
                }
                _ => {
                    assert_eq!(state.cursor("source").unwrap(), Some(json!(1)));
                    let delivery = state.next("db").unwrap().unwrap();
                    assert_eq!(delivery.record.source.external_id, "fixture");
                }
            }
        }
    }
}
