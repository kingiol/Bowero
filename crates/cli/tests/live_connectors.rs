use async_nats::jetstream::{self, consumer::pull};
use bowero_runtime::{LoadedPipeline, Registry, Runtime};
use futures_util::StreamExt;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::TempDir;

struct RuntimeProcess(Child);

impl RuntimeProcess {
    fn configure(dir: &Path, source: &Value) {
        let config = json!({
            "version":1,"id":"live_test","sources":{"live":source},
            "sinks":{"database":{"type":"sqlite","path":"output.db"}},
        });
        fs::write(dir.join("pipeline.yaml"), config.to_string()).unwrap();
    }

    fn spawn(dir: &Path, source: Value) -> Self {
        Self::configure(dir, &source);
        let mut command = if let Some(embedded) = std::env::var_os("BOWERO_LIVE_EMBEDDED") {
            Command::new(embedded)
        } else {
            let binary = candidate_package("bowero")
                .map(|bundle| bundle.join("bowero"))
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_bowero")));
            let mut command = Command::new(binary);
            command.arg("run");
            command
        };
        Self(
            command
                .current_dir(dir)
                .args(["pipeline.yaml", "--state-dir", "state"])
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

fn candidate_package(name: &str) -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("BOWERO_LIVE_CANDIDATE")?);
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "macos-arm64",
        ("linux", "x86_64") => "linux-x86_64",
        _ => panic!("No release candidate for this platform"),
    };
    Some(root.join(format!("{name}-{}-{platform}", env!("CARGO_PKG_VERSION"))))
}

fn source_files(kind: &str) -> (PathBuf, PathBuf) {
    if let Some(bundle) = candidate_package(&format!("bowero-source-{}", kind.replace('_', "-"))) {
        return (
            bundle.join("plugin.yaml"),
            bundle.join("bowero-source-plugin"),
        );
    }
    let manifest = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/official"
    ))
    .join(kind)
    .join("plugin.yaml");
    (
        manifest,
        PathBuf::from(env!("CARGO_BIN_EXE_bowero-source-plugin")),
    )
}

fn install_official_source(directory: &Path, mut source: Value) -> Value {
    let kind = source["type"].take();
    let (manifest, binary) = source_files(kind.as_str().unwrap());
    fs::copy(manifest, directory.join("plugin.yaml")).unwrap();
    fs::copy(binary, directory.join("bowero-source-plugin")).unwrap();
    source.as_object_mut().unwrap().remove("type");
    json!({"type":"external","manifest":"plugin.yaml","config":source})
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

fn records(dir: &Path) -> Vec<Value> {
    Connection::open(dir.join("output.db"))
        .unwrap()
        .prepare("SELECT record_json FROM records ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|row| {
            let mut record: Value = serde_json::from_str(&row.unwrap()).unwrap();
            record.as_object_mut().unwrap().remove("ingested_at");
            record
        })
        .collect()
}

fn deliveries_drained(state: &Connection) -> bool {
    state
        .query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM deliveries WHERE status != 'delivered')",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

async fn wait_for_drain(state: &Connection) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !deliveries_drained(state) {
        assert!(
            Instant::now() < deadline,
            "Pending live deliveries did not drain"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
#[ignore = "requires a real public GitHub repository with issues"]
async fn github_issues() {
    let dir = tempfile::tempdir().unwrap();
    let _runtime = RuntimeProcess::spawn(dir.path(), github_source());
    wait_for_count(
        dir.path(),
        "data_type='github.issue.v1' AND json_extract(record_json,'$.payload.number') > 0",
        1,
        Duration::from_secs(45),
    )
    .await;
}

#[tokio::test]
#[ignore = "requires a stable public GitHub repository with issues"]
async fn official_github_issues() {
    let shared = tempfile::tempdir().unwrap();
    let standalone = tempfile::tempdir().unwrap();
    let native = github_source();
    let plugin = install_official_source(shared.path(), native.clone());
    let reference = install_official_source(standalone.path(), native.clone());

    let expected = scan_github(shared.path(), native.clone()).await;
    assert!(!expected.is_empty(), "Expected at least one real issue");
    assert!(expected.iter().all(|record| {
        record["data_type"] == "github.issue.v1" && record["source"]["plugin"] == "github_issues"
    }));
    assert_eq!(scan_github(standalone.path(), reference).await, expected);
    assert_eq!(scan_github(shared.path(), plugin).await, expected);
    assert_eq!(scan_github(shared.path(), native).await, expected);
}

fn github_source() -> Value {
    let mut source = json!({
        "type":"github_issues",
        "repository":setting("BOWERO_GITHUB_REPOSITORY"),
        "poll_interval_seconds":300,
    });
    if std::env::var_os("BOWERO_GITHUB_TOKEN").is_some() {
        source["token"] = json!("${secret:BOWERO_GITHUB_TOKEN}");
    }
    source
}

async fn scan_github(dir: &Path, source: Value) -> Vec<Value> {
    RuntimeProcess::configure(dir, &source);
    let loaded = LoadedPipeline::load(dir.join("pipeline.yaml"), Registry::default()).unwrap();
    drop(Runtime::open(loaded, dir.join("state")).unwrap());
    let state = Connection::open(dir.join("state/runtime.db")).unwrap();
    state
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS github_scan_probe (completed INTEGER);
         DELETE FROM github_scan_probe;
         INSERT OR IGNORE INTO sources (id) VALUES ('live');
         CREATE TRIGGER IF NOT EXISTS github_scan_complete AFTER UPDATE OF error_code ON sources
         WHEN NEW.id = 'live' AND NEW.error_code IS NULL AND NEW.accepted_at IS OLD.accepted_at
         BEGIN INSERT INTO github_scan_probe VALUES (1); END;",
        )
        .unwrap();
    let mut runtime = RuntimeProcess::spawn(dir, source);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        // The first report clears any error before the Source starts.
        let complete: bool = state
            .query_row("SELECT count(*) >= 2 FROM github_scan_probe", [], |row| {
                row.get(0)
            })
            .unwrap();
        if complete && deliveries_drained(&state) {
            break;
        }
        assert!(
            runtime.0.try_wait().unwrap().is_none(),
            "GitHub Runtime exited"
        );
        assert!(
            Instant::now() < deadline,
            "GitHub scan did not complete and drain"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(runtime);
    records(dir)
}

#[tokio::test]
#[ignore = "requires an authorized test bot and a human sending a test message"]
async fn telegram_bot() {
    verify_telegram_bot(false).await;
}

#[tokio::test]
#[ignore = "requires an authorized test bot and a human sending a test message"]
async fn official_telegram_bot() {
    verify_telegram_bot(true).await;
}

async fn verify_telegram_bot(official: bool) {
    let _ = setting("BOWERO_TELEGRAM_BOT_TOKEN");
    let dir = tempfile::tempdir().unwrap();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let marker = format!("BOWERO-TELEGRAM-{}-", now.as_nanos());
    let native = json!({"type":"telegram_bot","token":"${secret:BOWERO_TELEGRAM_BOT_TOKEN}"});
    let mut stages = vec![native.clone()];
    if official {
        stages.push(install_official_source(dir.path(), native.clone()));
        stages.push(native);
    }
    let mut accepted = Vec::new();
    let mut previous_offset = 0_i64;
    for (stage, source) in stages.into_iter().enumerate() {
        let message = format!("{marker}{stage}");
        let _runtime = RuntimeProcess::spawn(dir.path(), source);
        println!("Send {message} to the test bot");
        println!("Press Enter after sending the message.");
        wait_for_operator_confirmation();
        wait_for_count(
            dir.path(),
            &format!("data_type='telegram.update.v1' AND json_extract(record_json, '$.payload.message.text') = '{message}'"),
            1,
            Duration::from_secs(120),
        ).await;
        let state = Connection::open(dir.path().join("state/runtime.db")).unwrap();
        wait_for_drain(&state).await;
        let marked: Vec<_> = records(dir.path())
            .into_iter()
            .filter(|record| {
                record["payload"]["message"]["text"].as_str() == Some(message.as_str())
            })
            .collect();
        assert_eq!(marked.len(), 1);
        let record = &marked[0];
        assert_eq!(record["source"]["plugin"], "telegram_bot");
        let update = record["payload"]["update_id"].as_i64().unwrap();
        assert_eq!(record["source"]["external_id"], update.to_string());
        let offset: i64 = state
            .query_row(
                "SELECT json_extract(cursor, '$.offset') FROM sources WHERE id='live'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(offset > previous_offset && offset > update);
        previous_offset = offset;
        accepted.extend(marked);
    }
    let actual = records(dir.path());
    for record in accepted {
        assert_eq!(
            actual
                .iter()
                .filter(|candidate| **candidate == record)
                .count(),
            1
        );
    }
}

#[tokio::test]
#[ignore = "requires an authorized Gmail test account and test emails"]
async fn gmail() {
    verify_gmail(false).await;
}

#[tokio::test]
#[ignore = "requires an authorized Gmail test account and test emails"]
async fn official_gmail() {
    verify_gmail(true).await;
}

async fn verify_gmail(official: bool) {
    let dir = tempfile::tempdir().unwrap();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let marker = format!("BOWERO-GMAIL-{}", now.as_nanos());
    let credentials = fs::canonicalize(setting("BOWERO_GMAIL_CREDENTIALS_FILE"))
        .expect("Gmail credentials file must exist");
    let source = json!({
        "type":"gmail","account":setting("BOWERO_GMAIL_ACCOUNT"),
        "credentials_file":credentials,
        "poll_interval_seconds":1,
        "initial_sync_days":1,
    });
    let incremental_source = if official {
        install_official_source(dir.path(), source.clone())
    } else {
        source.clone()
    };
    let initial = std::env::var("BOWERO_GMAIL_INITIAL_SUBJECT")
        .unwrap_or_else(|_| format!("{marker}-initial"));
    assert!(
        initial
            .strip_prefix("BOWERO-GMAIL-")
            .and_then(|value| value.strip_suffix("-initial"))
            .is_some_and(
                |value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
            ),
        "Expected a BOWERO-GMAIL-<digits>-initial test subject"
    );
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
    let state = Connection::open(dir.path().join("state/runtime.db")).unwrap();
    wait_for_drain(&state).await;
    drop(first);
    println!("Runtime is stopped.");
    confirm_gmail_message(&incremental);
    let second = RuntimeProcess::spawn(dir.path(), incremental_source);
    wait_for_count(
        dir.path(),
        &filter_by_subject(&incremental),
        1,
        Duration::from_secs(120),
    )
    .await;
    wait_for_gmail_checkpoint(dir.path(), initial_cursor).await;
    wait_for_drain(&state).await;
    drop(second);

    state
        .execute_batch(
            "CREATE TABLE gmail_replay_probe (cursor TEXT);
             CREATE TRIGGER gmail_replay_checkpoint AFTER UPDATE OF cursor ON sources
             WHEN NEW.id = 'live' AND NEW.cursor IS NOT NULL BEGIN
                 INSERT INTO gmail_replay_probe VALUES (NEW.cursor);
             END;",
        )
        .unwrap();
    let mut third = RuntimeProcess::spawn(dir.path(), source.clone());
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
    drop(third);
    let marked_records = |path: &Path| {
        records(path)
            .into_iter()
            .filter(|record| {
                let subject = record["payload"]["subject"].as_str();
                subject == Some(initial.as_str()) || subject == Some(incremental.as_str())
            })
            .collect::<Vec<_>>()
    };
    let expected = marked_records(dir.path());
    assert_eq!(expected.len(), 2);
    assert_ne!(
        expected[0]["payload"]["subject"],
        expected[1]["payload"]["subject"]
    );
    if official {
        let reference = tempfile::tempdir().unwrap();
        let plugin = install_official_source(reference.path(), source);
        let _runtime = RuntimeProcess::spawn(reference.path(), plugin);
        for subject in [&initial, &incremental] {
            wait_for_count(
                reference.path(),
                &filter_by_subject(subject),
                1,
                Duration::from_secs(120),
            )
            .await;
        }
        assert_eq!(marked_records(reference.path()), expected);
    }
}

fn confirm_gmail_message(subject: &str) {
    println!("Ensure the email with subject {subject} is in the test Inbox.");
    println!("Press Enter after the message is visible in the Inbox.");
    wait_for_operator_confirmation();
}

fn wait_for_operator_confirmation() {
    io::stdout().flush().unwrap();
    assert!(
        io::stdin().read_line(&mut String::new()).unwrap() > 0,
        "Live acceptance requires an interactive terminal"
    );
}

async fn wait_for_gmail_checkpoint(dir: &Path, previous: u64) -> u64 {
    let db = Connection::open(dir.join("state/runtime.db")).unwrap();
    // The first test message can be delivered well before the Inbox snapshot finishes.
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let (cursor, source_error): (Option<String>, Option<String>) = db
            .query_row(
                "SELECT json_extract(cursor, '$'), error_code FROM sources WHERE id='live'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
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
            "Gmail checkpoint did not advance (source error: {source_error:?})"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
#[ignore = "requires a real isolated JetStream broker"]
async fn jetstream_redelivery() {
    verify_jetstream_redelivery(false).await;
}

#[tokio::test]
#[ignore = "requires a real isolated JetStream broker"]
async fn official_jetstream_redelivery() {
    verify_jetstream_redelivery(true).await;
}

async fn verify_jetstream_redelivery(official: bool) {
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
    let native =
        json!({"type":"nats_jetstream","url":url,"stream":prefix,"consumer":"BOWERO_WORKER"});
    let source = if official {
        use std::os::unix::fs::PermissionsExt;
        let (fixture, binary) = source_files("nats_jetstream");
        let manifest = fs::read_to_string(fixture)
            .unwrap()
            .replace(
                "entry: ./bowero-source-plugin",
                "entry: ./source_commit_crash.py",
            )
            .replace(
                "args: [nats_jetstream]",
                "args: [./bowero-source-plugin, nats_jetstream]",
            );
        fs::write(dir.path().join("plugin.yaml"), manifest).unwrap();
        let proxy = dir.path().join("source_commit_crash.py");
        fs::write(&proxy, include_bytes!("fixtures/source_commit_crash.py")).unwrap();
        fs::set_permissions(&proxy, fs::Permissions::from_mode(0o700)).unwrap();
        fs::copy(binary, dir.path().join("bowero-source-plugin")).unwrap();
        let mut options = native.clone();
        options.as_object_mut().unwrap().remove("type");
        json!({"type":"external","manifest":"plugin.yaml","config":options})
    } else {
        native.clone()
    };
    let runtime = RuntimeProcess::spawn(dir.path(), source);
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
        let floor = if official { 6 } else { 4 };
        if info.num_ack_pending == 0 && info.ack_floor.consumer_sequence >= floor {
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
    if official {
        assert!(dir.path().join("before-submission").is_file());
        assert!(dir.path().join("after-commit").is_file());
    }
    drop(runtime);

    if official {
        let plugin = install_official_source(dir.path(), native.clone());
        let state = Connection::open(dir.path().join("state/runtime.db")).unwrap();
        for (source, seq) in [(native.clone(), 4_u64), (plugin, 5)] {
            let mut runtime = RuntimeProcess::spawn(dir.path(), source);
            js.publish(subject.clone(), json!({"case":seq}).to_string().into())
                .await
                .unwrap()
                .await
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                let info = consumer.info().await.unwrap();
                if info.ack_floor.stream_sequence == seq && deliveries_drained(&state) {
                    break;
                }
                assert!(
                    runtime.0.try_wait().unwrap().is_none(),
                    "JetStream Runtime exited"
                );
                assert!(
                    Instant::now() < deadline,
                    "JetStream did not drain after switching deployment"
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }

        stream
            .create_consumer(pull::Config {
                durable_name: Some("BOWERO_REFERENCE".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let reference = tempfile::tempdir().unwrap();
        let mut reference_source = native;
        reference_source["consumer"] = json!("BOWERO_REFERENCE");
        let _runtime = RuntimeProcess::spawn(reference.path(), reference_source);
        wait_for_count(
            reference.path(),
            "data_type='nats.message.v1'",
            5,
            Duration::from_secs(15),
        )
        .await;
        let actual = records(dir.path());
        assert_eq!(actual.len(), 5);
        assert_eq!(actual, records(reference.path()));
    }

    js.delete_stream(prefix).await.unwrap();
}
