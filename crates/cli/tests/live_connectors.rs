use async_nats::jetstream::{self, consumer::pull};
use futures_util::StreamExt;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::TempDir;

struct RuntimeProcess(Child);

impl RuntimeProcess {
    fn spawn(dir: &Path, source: Value) -> Self {
        let config = json!({
            "version":1,"id":"live_test","sources":{"live":source},
            "sinks":{"database":{"type":"sqlite","path":"output.db"}},
        });
        fs::write(dir.join("pipeline.yaml"), config.to_string()).unwrap();
        Self(
            Command::new(env!("CARGO_BIN_EXE_bowero"))
                .current_dir(dir)
                .args(["run", "pipeline.yaml", "--state-dir", "state"])
                .stdin(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }
}

impl Drop for RuntimeProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn setting(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is required for this live test"))
}

async fn wait_for_count(dir: &Path, condition: &str, count: i64, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    let path = dir.join("output.db");
    while Instant::now() < deadline {
        if path.is_file()
            && let Ok(db) = Connection::open(&path)
            && let Ok(found) = db.query_row(
                &format!("SELECT count(*) FROM records WHERE {condition}"),
                [],
                |row| row.get::<_, i64>(0),
            )
            && found >= count
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("Timed out waiting for {count} expected records");
}

#[tokio::test]
#[ignore = "requires a real public GitHub repository with issues"]
async fn github_issues() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = json!({
        "type":"github_issues",
        "repository":setting("BOWERO_GITHUB_REPOSITORY"),
        "poll_interval_seconds":1,
    });
    if std::env::var_os("BOWERO_GITHUB_TOKEN").is_some() {
        source["token"] = json!("${secret:BOWERO_GITHUB_TOKEN}");
    }
    let _runtime = RuntimeProcess::spawn(dir.path(), source);
    wait_for_count(
        dir.path(),
        "data_type='github.issue.v1' AND json_extract(record_json,'$.payload.number') > 0",
        1,
        Duration::from_secs(45),
    )
    .await;
}

#[tokio::test]
#[ignore = "requires an authorized test bot and a human sending a test message"]
async fn telegram_bot() {
    let _ = setting("BOWERO_TELEGRAM_BOT_TOKEN");
    let dir = tempfile::tempdir().unwrap();
    let marker = format!("BOWERO-TELEGRAM-{}", std::process::id());
    let _runtime = RuntimeProcess::spawn(
        dir.path(),
        json!({"type":"telegram_bot","token":"${secret:BOWERO_TELEGRAM_BOT_TOKEN}"}),
    );
    println!("Send {marker} to the test bot");
    wait_for_count(
        dir.path(),
        &format!("instr(record_json, '{marker}') > 0"),
        1,
        Duration::from_secs(120),
    )
    .await;
}

#[tokio::test]
#[ignore = "requires an authorized Gmail test account and test emails"]
async fn gmail() {
    let dir = tempfile::tempdir().unwrap();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let marker = format!("BOWERO-GMAIL-{}", now.as_nanos());
    let credentials = fs::canonicalize(setting("BOWERO_GMAIL_CREDENTIALS_FILE"))
        .expect("Gmail credentials file must exist");
    let source = json!({
        "type":"gmail","account":setting("BOWERO_GMAIL_ACCOUNT"),
        "credentials_file":credentials,
        "poll_interval_seconds":1,
    });
    let initial = format!("{marker}-initial");
    let incremental = format!("{marker}-incremental");
    let filter_by_subject = |subject: &str| {
        format!(
            "data_type='communication.email.v1' AND json_extract(record_json, '$.payload.subject') = '{subject}'"
        )
    };
    confirm_gmail_message(&initial);
    let first = RuntimeProcess::spawn(dir.path(), source.clone());
    wait_for_count(
        dir.path(),
        &filter_by_subject(&initial),
        1,
        Duration::from_secs(120),
    )
    .await;
    let initial_cursor = wait_for_gmail_checkpoint(dir.path(), 0).await;
    drop(first);
    println!("Runtime is stopped.");
    confirm_gmail_message(&incremental);
    let second = RuntimeProcess::spawn(dir.path(), source.clone());
    wait_for_count(
        dir.path(),
        &filter_by_subject(&incremental),
        1,
        Duration::from_secs(120),
    )
    .await;
    wait_for_gmail_checkpoint(dir.path(), initial_cursor).await;
    drop(second);

    let state = Connection::open(dir.path().join("state/runtime.db")).unwrap();
    state
        .execute_batch(
            "CREATE TABLE gmail_replay_probe (cursor TEXT);
             CREATE TRIGGER gmail_replay_checkpoint AFTER UPDATE OF cursor ON sources
             WHEN NEW.id = 'live' AND NEW.cursor IS NOT NULL BEGIN
                 INSERT INTO gmail_replay_probe VALUES (NEW.cursor);
             END;",
        )
        .unwrap();
    let mut third = RuntimeProcess::spawn(dir.path(), source);
    let deadline = Instant::now() + Duration::from_secs(15);
    while !state
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM gmail_replay_probe)",
            [],
            |row| row.get::<_, bool>(0),
        )
        .unwrap()
    {
        assert!(
            third.0.try_wait().unwrap().is_none(),
            "Gmail Runtime exited"
        );
        assert!(
            Instant::now() < deadline,
            "Gmail did not checkpoint after restart"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let db = Connection::open(dir.path().join("output.db")).unwrap();
    for subject in [initial, incremental] {
        let count: i64 = db
            .query_row(
                &format!(
                    "SELECT count(*) FROM records WHERE {}",
                    filter_by_subject(&subject)
                ),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "Unexpected delivery count for {subject}");
    }
}

fn confirm_gmail_message(subject: &str) {
    println!("Send an email with subject {subject} to the test Inbox.");
    println!("Press Enter after the message is visible in the Inbox.");
    io::stdout().flush().unwrap();
    assert!(
        io::stdin().read_line(&mut String::new()).unwrap() > 0,
        "Gmail live acceptance requires an interactive terminal"
    );
}

async fn wait_for_gmail_checkpoint(dir: &Path, previous: u64) -> u64 {
    let db = Connection::open(dir.join("state/runtime.db")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let cursor: Option<String> = db
            .query_row(
                "SELECT json_extract(cursor, '$') FROM sources WHERE id='live'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        if let Some(cursor) = cursor
            && let Ok(cursor) = cursor.parse::<u64>()
            && cursor > previous
        {
            return cursor;
        }
        assert!(
            Instant::now() < deadline,
            "Gmail checkpoint did not advance"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
#[ignore = "requires a real isolated JetStream broker"]
async fn jetstream_redelivery() {
    let url = setting("BOWERO_NATS_URL");
    let dir = TempDir::new().unwrap();
    let prefix = format!("BOWERO_TEST_{}", std::process::id());
    let subject = format!("{}.events", prefix.to_ascii_lowercase());
    let client = async_nats::connect(&url).await.unwrap();
    let js = jetstream::new(client);
    let stream = js
        .create_stream(jetstream::stream::Config {
            name: prefix.clone(),
            subjects: vec![subject.clone()],
            ..Default::default()
        })
        .await
        .unwrap();
    let mut consumer = stream
        .create_consumer(pull::Config {
            durable_name: Some("BOWERO_WORKER".into()),
            ack_wait: Duration::from_secs(1),
            max_ack_pending: 1,
            ..Default::default()
        })
        .await
        .unwrap();
    for value in 1..=3 {
        js.publish(subject.clone(), json!({"case":value}).to_string().into())
            .await
            .unwrap()
            .await
            .unwrap();
    }
    let mut batch = consumer
        .batch()
        .max_messages(1)
        .expires(Duration::from_secs(3))
        .messages()
        .await
        .unwrap();
    let delivered = batch.next().await.unwrap().unwrap();
    assert_eq!(delivered.info().unwrap().stream_sequence, 1);
    drop(batch);
    let runtime = RuntimeProcess::spawn(
        dir.path(),
        json!({
            "type":"nats_jetstream","url":url,"stream":prefix,"consumer":"BOWERO_WORKER"
        }),
    );
    wait_for_count(
        dir.path(),
        "data_type='nats.message.v1'",
        3,
        Duration::from_secs(20),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let info = consumer.info().await.unwrap();
        if info.num_ack_pending == 0 && info.ack_floor.consumer_sequence >= 4 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "ACK floor did not show all messages including the redelivery"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let db = Connection::open(dir.path().join("output.db")).unwrap();
    let count: i64 = db
        .query_row("SELECT count(DISTINCT id) FROM records", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 3);
    drop(runtime);
    js.delete_stream(prefix).await.unwrap();
}
