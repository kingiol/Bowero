use rusqlite::Connection;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bowero"))
}

fn example_path() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples"))
}

fn copy_example(name: &str) -> TempDir {
    fn copy_tree(source: &Path, dest: &Path) {
        fs::create_dir_all(dest).unwrap();
        for entry in fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() == "output" {
                continue;
            }
            let target = dest.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let temp = tempfile::tempdir().unwrap();
    copy_tree(&example_path().join(name), temp.path());
    temp
}

fn assert_success(output: Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_once(directory: &Path) {
    assert_success(
        cli()
            .current_dir(directory)
            .args(["run", "pipeline.yaml", "--once", "--state-dir", "state"])
            .output()
            .unwrap(),
    );
}

fn record_count(directory: &Path, file: &str, table: &str) -> i64 {
    let db = Connection::open(directory.join(file)).unwrap();
    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn offline_pipeline_keeps_counts_on_restart() {
    let temp = copy_example("offline");
    for _ in 0..2 {
        run_once(temp.path());
        assert_eq!(
            record_count(temp.path(), "output/activity.db", "records"),
            3
        );
        let jsonl = fs::read_to_string(temp.path().join("output/activity.jsonl")).unwrap();
        assert_eq!(jsonl.lines().count(), 3);
        assert!(
            jsonl
                .lines()
                .all(|line| serde_json::from_str::<serde_json::Value>(line).is_ok())
        );
    }
}

#[tokio::test]
async fn supervised_serve_reports_its_bound_address_and_releases_state_on_eof() {
    use std::process::Stdio;
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, BufReader};

    let example = copy_example("offline");
    run_once(example.path());
    for _ in 0..2 {
        let mut command = tokio::process::Command::from(cli());
        command
            .current_dir(example.path())
            .env("BOWERO_CONTROL_TOKEN", "test-control-token")
            .args([
                "serve",
                "pipeline.yaml",
                "--state-dir",
                "state",
                "--listen",
                "127.0.0.1:0",
                "--supervised",
                "--no-start",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            let mut stdout = BufReader::new(child.stdout.take().unwrap());
            let mut line = String::new();
            stdout.read_line(&mut line).await.unwrap();
            let ready: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(ready["event"], "ready");
            let url = format!("http://{}/v1/status", ready["address"].as_str().unwrap());
            let status: serde_json::Value = reqwest::Client::new()
                .get(url)
                .bearer_auth("test-control-token")
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(status["phase"], "stopped");
            assert_eq!(status["sinks"]["database"]["delivered"], 3);
            drop(child.stdin.take().unwrap());
            assert!(child.wait().await.unwrap().success());
        })
        .await
        .expect("supervised Runtime should start and stop promptly");
    }
}

#[test]
fn unsupported_state_is_rejected_without_modifying_the_database() {
    let temp = copy_example("offline");
    let directory = temp.path();
    fs::create_dir(directory.join("state")).unwrap();
    let state = directory.join("state/runtime.db");
    Connection::open(&state)
        .unwrap()
        .execute_batch(
            "PRAGMA user_version=2;
             CREATE TABLE future_schema (value TEXT NOT NULL);
             INSERT INTO future_schema VALUES ('preserve');",
        )
        .unwrap();
    let original = fs::read(&state).unwrap();
    let output = cli()
        .current_dir(directory)
        .args(["run", "pipeline.yaml", "--once", "--state-dir", "state"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("state_version"));
    assert_eq!(fs::read(state).unwrap(), original);
    assert!(!directory.join("output").exists());
}

#[test]
fn external_source_and_sink_run_from_an_independent_directory() {
    let temp = copy_example("plugins");
    for _ in 0..2 {
        run_once(temp.path());
        assert_eq!(
            record_count(temp.path(), "output/activity.db", "records"),
            3
        );
        assert_eq!(record_count(temp.path(), "output/plugin.db", "output"), 3);
    }
}

#[test]
fn official_jsonl_plugin_preserves_records_when_switching_deployment() {
    let builtin = copy_example("offline");
    run_once(builtin.path());
    let external = copy_example("offline");
    let install = external.path().join("installed");
    fs::create_dir(&install).unwrap();
    let fixture = example_path().join("official/local_jsonl");
    fs::copy(fixture.join("plugin.yaml"), install.join("plugin.yaml")).unwrap();
    fs::copy(
        env!("CARGO_BIN_EXE_bowero-source-plugin"),
        install.join("bowero-source-plugin"),
    )
    .unwrap();
    let pipeline = external.path().join("pipeline.yaml");
    let native_config = fs::read_to_string(&pipeline).unwrap();
    let plugin_config = fs::read_to_string(fixture.join("pipeline.yaml"))
        .unwrap()
        .replace("./plugin.yaml", "./installed/plugin.yaml");
    for config in [&plugin_config, &native_config, &plugin_config] {
        fs::write(&pipeline, config).unwrap();
        run_once(external.path());
    }
    let records = |directory: &Path| {
        fs::read_to_string(directory.join("output/activity.jsonl"))
            .unwrap()
            .lines()
            .map(|line| {
                let mut record: serde_json::Value = serde_json::from_str(line).unwrap();
                record.as_object_mut().unwrap().remove("ingested_at");
                record
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(records(builtin.path()), records(external.path()));
    assert_eq!(
        record_count(external.path(), "output/activity.db", "records"),
        3
    );
    let state = Connection::open(external.path().join("state/runtime.db")).unwrap();
    let cursor: i64 = state
        .query_row(
            "SELECT json_extract(cursor, '$.line') FROM sources WHERE id='local_fixture'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cursor, 3);

    fs::write(
        &pipeline,
        plugin_config.replace("./output/activity.db", "./input.jsonl"),
    )
    .unwrap();
    let output = cli().args(["validate"]).arg(&pipeline).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Conflicting output path"));
}

#[test]
fn conflicting_output_is_rejected_before_runtime_starts() {
    let temp = copy_example("offline");
    let file = temp.path().join("pipeline.yaml");
    let contents = fs::read_to_string(&file)
        .unwrap()
        .replace("./output/activity.db", "./input.jsonl");
    fs::write(&file, contents).unwrap();
    let result = cli()
        .current_dir(temp.path())
        .args(["validate", "pipeline.yaml"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(!temp.path().join("output").exists());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Conflicting output path"));
}

#[test]
fn failed_jsonl_delivery_can_be_retried_without_rewriting_sqlite() {
    let temp = copy_example("offline");
    let archive = temp.path().join("output/activity.jsonl");
    fs::create_dir_all(archive.parent().unwrap()).unwrap();
    fs::write(&archive, "broken complete line\n").unwrap();
    let run = cli()
        .current_dir(temp.path())
        .args(["run", "pipeline.yaml", "--once", "--state-dir", "state"])
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(
        record_count(temp.path(), "output/activity.db", "records"),
        3
    );

    let db = Connection::open(temp.path().join("state/runtime.db")).unwrap();
    let mut query = db
        .prepare("SELECT id FROM deliveries WHERE sink='archive' AND status='needs_attention'")
        .unwrap();
    let retries = query
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(retries.len(), 3);
    drop(query);
    drop(db);
    fs::write(&archive, "torn unfinished write").unwrap();
    for id in retries {
        let retry = cli()
            .current_dir(temp.path())
            .args(["deliveries", "retry", &id, "--state-dir", "state"])
            .output()
            .unwrap();
        assert_success(retry);
    }
    run_once(temp.path());
    assert_eq!(fs::read_to_string(&archive).unwrap().lines().count(), 3);
    assert_eq!(
        record_count(temp.path(), "output/activity.db", "records"),
        3
    );
}

#[tokio::test]
async fn webhook_acknowledges_durable_replay_and_rejects_a_conflicting_key() {
    verify_webhook(WebhookMode::Builtin).await;
}

#[tokio::test]
async fn official_webhook_acknowledges_only_after_durable_acceptance() {
    verify_webhook(WebhookMode::Official).await;
}

#[tokio::test]
async fn official_webhook_replays_when_the_commit_reply_is_lost() {
    verify_webhook(WebhookMode::Crash).await;
}

enum WebhookMode {
    Builtin,
    Official,
    Crash,
}

async fn verify_webhook(mode: WebhookMode) {
    use reqwest::StatusCode;
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir().unwrap();
    let reservation = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = reservation.local_addr().unwrap();
    let mut config = serde_json::json!({
        "version":1,"id":"webhook",
        "sources":{"events":{"type":"http_webhook","listen":addr.to_string(),
            "token":"${secret:BOWERO_WEBHOOK_TEST_TOKEN}"}},
        "sinks":{"database":{"type":"sqlite","path":"output.db"}}
    });
    if !matches!(mode, WebhookMode::Builtin) {
        fs::copy(
            example_path().join("official/http_webhook/plugin.yaml"),
            temp.path().join("plugin.yaml"),
        )
        .unwrap();
        fs::copy(
            env!("CARGO_BIN_EXE_bowero-source-plugin"),
            temp.path().join("bowero-source-plugin"),
        )
        .unwrap();
        if matches!(mode, WebhookMode::Crash) {
            let manifest = temp.path().join("plugin.yaml");
            let updated = fs::read_to_string(&manifest)
                .unwrap()
                .replace(
                    "entry: ./bowero-source-plugin",
                    "entry: ./source_commit_crash.py",
                )
                .replace(
                    "args: [http_webhook]",
                    "args: [./bowero-source-plugin, http_webhook]",
                );
            fs::write(manifest, updated).unwrap();
            let proxy = temp.path().join("source_commit_crash.py");
            fs::write(&proxy, include_bytes!("fixtures/source_commit_crash.py")).unwrap();
            fs::set_permissions(&proxy, fs::Permissions::from_mode(0o700)).unwrap();
        }
        config["sources"]["events"] = serde_json::json!({
            "type":"external","manifest":"plugin.yaml","config":{
                "listen": addr.to_string(), "token":"${secret:BOWERO_WEBHOOK_TEST_TOKEN}"
            }
        });
    }
    fs::write(temp.path().join("pipeline.yaml"), config.to_string()).unwrap();
    drop(reservation);
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_bowero"));
    child
        .current_dir(temp.path())
        .env("BOWERO_WEBHOOK_TEST_TOKEN", "test-token")
        .args(["run", "pipeline.yaml", "--state-dir", "state"])
        .kill_on_drop(true);
    let mut child = child.spawn().unwrap();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let endpoint = format!("http://{addr}/events");
    let wait_until_ready = || async {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if let Ok(response) = client.post(&endpoint).body("{}").send().await {
                assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Webhook listener failed to start"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    };
    wait_until_ready().await;
    let post = |body: &'static str| {
        client
            .post(&endpoint)
            .bearer_auth("test-token")
            .header("Idempotency-Key", "event-001")
            .body(body)
            .send()
    };
    assert_eq!(
        post("not json").await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    if matches!(mode, WebhookMode::Official) {
        let db = Connection::open(temp.path().join("state/runtime.db")).unwrap();
        db.execute_batch("CREATE TRIGGER reject_source_record BEFORE INSERT ON records BEGIN SELECT RAISE(ABORT, 'test write failure'); END;").unwrap();
        let response = post("{\"test\":1}").await.unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(response.headers().contains_key("retry-after"));
        db.execute_batch("DROP TRIGGER reject_source_record;")
            .unwrap();
        db.execute_batch(
            "WITH RECURSIVE slots(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM slots WHERE n < 10000)
             INSERT INTO records (id,digest,body,size)
             SELECT 'capacity-test-' || n, 'sample', '{}', 2 FROM slots;",
        )
        .unwrap();
        let response = post("{\"test\":1}").await.unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(response.headers().contains_key("retry-after"));
        let error: serde_json::Value = response.json().await.unwrap();
        assert_eq!(error["code"], "capacity_reached");
        assert_eq!(
            record_count(temp.path(), "state/runtime.db", "records"),
            10_000
        );
        db.execute_batch("DELETE FROM records WHERE id LIKE 'capacity-test-%';")
            .unwrap();
    }
    if matches!(mode, WebhookMode::Crash) {
        for (marker, records) in [("before-submission", 0), ("after-commit", 1)] {
            if let Ok(response) = post("{\"test\":1}").await {
                assert_eq!(
                    response.status(),
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Unexpected Webhook response during {marker}"
                );
                assert!(response.headers().contains_key("retry-after"));
                let body: serde_json::Value = response.json().await.unwrap();
                assert_eq!(body["code"], "plugin_exit");
            }
            assert!(temp.path().join(marker).is_file());
            assert_eq!(
                record_count(temp.path(), "state/runtime.db", "records"),
                records
            );
            wait_until_ready().await;
        }
    }
    assert_eq!(
        post("{\"test\":1}").await.unwrap().status(),
        StatusCode::ACCEPTED
    );
    assert_eq!(
        post("{\"test\":1}").await.unwrap().status(),
        StatusCode::ACCEPTED
    );
    assert_eq!(
        post("{\"test\":2}").await.unwrap().status(),
        StatusCode::CONFLICT
    );

    child.kill().await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while tokio::net::TcpStream::connect(addr).await.is_ok() {
        assert!(
            Instant::now() < deadline,
            "Webhook listener survived its host"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    child = tokio::process::Command::new(env!("CARGO_BIN_EXE_bowero"))
        .current_dir(temp.path())
        .env("BOWERO_WEBHOOK_TEST_TOKEN", "test-token")
        .args(["run", "pipeline.yaml", "--state-dir", "state"])
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    let path = temp.path().join("output.db");
    loop {
        let replay = post("{\"test\":1}").await;
        if path.is_file()
            && replay.is_ok_and(|response| response.status() == StatusCode::ACCEPTED)
            && let Ok(db) = Connection::open(&path)
            && let Ok(count) =
                db.query_row("SELECT count(*) FROM records", [], |r| r.get::<_, i64>(0))
            && count == 1
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Durably accepted Webhook was not delivered"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    child.kill().await.unwrap();
}

#[test]
fn rejects_incompatible_external_plugin_handshake() {
    let temp = copy_example("plugins");
    let script = temp.path().join("python_source/source.py");
    let contents = fs::read_to_string(&script)
        .unwrap()
        .replace("\"protocol_version\": 1", "\"protocol_version\": 2");
    fs::write(&script, contents).unwrap();
    let output = cli()
        .current_dir(temp.path())
        .args(["run", "pipeline.yaml", "--once", "--state-dir", "state"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("plugin_incompatible"));
    assert!(!temp.path().join("output/activity.db").exists());
}

#[test]
fn restart_replays_a_sink_write_when_the_runtime_did_not_receive_the_ack() {
    use std::time::{Duration, Instant};
    let temp = copy_example("plugins");
    let script = temp.path().join("python_sink/sink.py");
    let contents = fs::read_to_string(&script)
        .unwrap()
        .replace("import sys\n", "import sys\nimport time\n")
        .replace(
            "                result = {\"status\": \"committed\"}",
            concat!(
                "                if not Path('written-before-ack').exists():\n",
                "                    Path('written-before-ack').touch()\n",
                "                    time.sleep(3)\n",
                "                result = {\"status\": \"committed\"}",
            ),
        );
    fs::write(&script, contents).unwrap();
    let mut child = cli()
        .current_dir(temp.path())
        .args(["run", "pipeline.yaml", "--once", "--state-dir", "state"])
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    while !temp.path().join("python_sink/written-before-ack").exists() {
        if child.try_wait().unwrap().is_some() || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("plugin did not reach its durable write");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(record_count(temp.path(), "output/plugin.db", "output"), 1);
    child.kill().unwrap();
    child.wait().unwrap();

    let db = Connection::open(temp.path().join("state/runtime.db")).unwrap();
    let confirmed: i64 = db
        .query_row(
            "SELECT count(*) FROM deliveries WHERE sink='custom_sink' AND status='delivered'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(confirmed, 0);
    drop(db);
    run_once(temp.path());
    assert_eq!(record_count(temp.path(), "output/plugin.db", "output"), 3);
    assert_eq!(
        record_count(temp.path(), "output/activity.db", "records"),
        3
    );
}

#[test]
fn invalid_external_plugin_frames_are_reported() {
    let temp = copy_example("plugins");
    let script = temp.path().join("python_source/source.py");
    fs::write(
        &script,
        "#!/usr/bin/env python3\nprint('invalid RPC', flush=True)\n",
    )
    .unwrap();
    let output = cli()
        .current_dir(temp.path())
        .args(["run", "pipeline.yaml", "--once", "--state-dir", "state"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("plugin_protocol"));
}

#[test]
fn runtime_refuses_state_lock_contention_and_revised_output_with_pending_deliveries() {
    let temp = copy_example("offline");
    let archive = temp.path().join("output/activity.jsonl");
    fs::create_dir_all(archive.parent().unwrap()).unwrap();
    fs::write(&archive, "broken complete line\n").unwrap();
    fs::create_dir_all(temp.path().join("state")).unwrap();
    let lock = fs::File::create(temp.path().join("state/runtime.lock")).unwrap();
    lock.try_lock().unwrap();
    let launch = || {
        cli()
            .current_dir(temp.path())
            .args(["run", "pipeline.yaml", "--once", "--state-dir", "state"])
            .output()
            .unwrap()
    };
    let locked = launch();
    assert_eq!(locked.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&locked.stderr).contains("state_locked"));
    drop(lock);
    let incomplete = launch();
    assert_eq!(incomplete.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&incomplete.stderr).contains("delivery_failed"));
    let file = temp.path().join("pipeline.yaml");
    let yaml = fs::read_to_string(&file)
        .unwrap()
        .replace("./output/activity.jsonl", "./output/revised.jsonl");
    fs::write(file, yaml).unwrap();
    let rejected = launch();
    assert_eq!(rejected.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("Drain outstanding deliveries"));
    assert!(!temp.path().join("output/revised.jsonl").exists());
}

#[test]
fn plugin_handshake_cannot_block_the_runtime_indefinitely() {
    let temp = copy_example("plugins");
    let script = temp.path().join("python_source/source.py");
    fs::write(
        &script,
        "#!/usr/bin/env python3\nimport time\ntime.sleep(30)\n",
    )
    .unwrap();
    let output = cli()
        .current_dir(temp.path())
        .args(["run", "pipeline.yaml", "--once", "--state-dir", "state"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("plugin_timeout"));
}

#[test]
fn replay_of_a_completed_jsonl_append_can_duplicate_only_that_destination() {
    let temp = copy_example("offline");
    run_once(temp.path());
    let path = temp.path().join("output/activity.jsonl");
    let first_line = fs::read_to_string(&path)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_owned();
    let first: serde_json::Value = serde_json::from_str(&first_line).unwrap();
    let id = first["id"].as_str().unwrap();

    // Reconstruct the durable state left if the process stops after the append and before settling it.
    let mut db = Connection::open(temp.path().join("state/runtime.db")).unwrap();
    let tx = db.transaction().unwrap();
    tx.execute(
        "UPDATE records SET body=?1,size=?2 WHERE id=?3",
        rusqlite::params![first_line, first_line.len() as i64, id],
    )
    .unwrap();
    tx.execute(
        "UPDATE deliveries SET status='pending' WHERE record_id=?1 AND sink='archive'",
        [id],
    )
    .unwrap();
    tx.commit().unwrap();
    drop(db);

    run_once(temp.path());
    let archive = fs::read_to_string(&path).unwrap();
    assert_eq!(archive.lines().count(), 4);
    assert_eq!(
        archive
            .lines()
            .filter(|line| { serde_json::from_str::<serde_json::Value>(line).unwrap()["id"] == id })
            .count(),
        2
    );
    assert_eq!(
        record_count(temp.path(), "output/activity.db", "records"),
        3
    );
}

#[test]
fn rejects_a_retargeted_output_alias_while_deliveries_are_outstanding() {
    use std::os::unix::fs::symlink;

    let temp = copy_example("offline");
    let original = temp.path().join("original");
    let replacement = temp.path().join("replacement");
    let alias = temp.path().join("alias");
    fs::create_dir(&original).unwrap();
    fs::create_dir(&replacement).unwrap();
    fs::write(original.join("archive.jsonl"), "broken complete line\n").unwrap();
    symlink(&original, &alias).unwrap();
    let config = temp.path().join("pipeline.yaml");
    let yaml = fs::read_to_string(&config)
        .unwrap()
        .replace("./output/activity.jsonl", "./alias/archive.jsonl");
    fs::write(config, yaml).unwrap();

    let run = || {
        cli()
            .current_dir(temp.path())
            .args(["run", "pipeline.yaml", "--once", "--state-dir", "state"])
            .output()
            .unwrap()
    };
    let first = run();
    assert_eq!(first.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&first.stderr).contains("delivery_failed"));
    assert_eq!(
        record_count(temp.path(), "output/activity.db", "records"),
        3
    );

    fs::remove_file(&alias).unwrap();
    symlink(&replacement, &alias).unwrap();
    let rejected = run();
    assert_eq!(rejected.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("Drain outstanding deliveries"));
    assert!(!replacement.join("archive.jsonl").exists());
}

#[test]
fn rejects_a_changed_plugin_manifest_with_outstanding_deliveries() {
    let temp = copy_example("plugins");
    let sink = temp.path().join("python_sink/sink.py");
    let source = fs::read_to_string(&sink).unwrap().replace(
        "{\"status\": \"committed\"}",
        "{\"status\": \"permanent_error\"}",
    );
    fs::write(sink, source).unwrap();
    let run = || {
        cli()
            .current_dir(temp.path())
            .args(["run", "pipeline.yaml", "--once", "--state-dir", "state"])
            .output()
            .unwrap()
    };
    let first = run();
    assert_eq!(first.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&first.stderr).contains("delivery_failed"));
    let manifest = temp.path().join("python_sink/plugin.yaml");
    let revised = fs::read_to_string(&manifest)
        .unwrap()
        .replace("version: 0.1.0", "version: 0.1.1");
    fs::write(manifest, revised).unwrap();
    let restarted = run();
    assert_eq!(restarted.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&restarted.stderr).contains("Drain outstanding deliveries"));
}

#[test]
fn rejects_hardlinks_from_sink_to_input() {
    let temp = copy_example("offline");
    let path = temp.path().join("pipeline.yaml");
    let yaml = fs::read_to_string(&path)
        .unwrap()
        .replace("./output/activity.jsonl", "./hardlinked-input.jsonl");
    fs::write(path, yaml).unwrap();
    fs::hard_link(
        temp.path().join("input.jsonl"),
        temp.path().join("hardlinked-input.jsonl"),
    )
    .unwrap();
    let result = cli()
        .current_dir(temp.path())
        .args(["validate", "pipeline.yaml"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("Conflicting output path"));
    assert_eq!(
        fs::read_to_string(temp.path().join("input.jsonl"))
            .unwrap()
            .lines()
            .count(),
        3
    );
}
