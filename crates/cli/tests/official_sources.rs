use axum::{Json, Router, extract::State, http::StatusCode, response::IntoResponse, routing::get};
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;
use std::{
    fs,
    path::Path,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[tokio::test]
async fn official_http_source_recovers_after_rate_limits_timeouts_and_restart() {
    let stage = Arc::new(AtomicUsize::new(0));
    let routes = Router::new()
        .route(
            "/items",
            get(
                |State(stage): State<Arc<AtomicUsize>>, headers: axum::http::HeaderMap| async move {
                    if headers
                        .get("authorization")
                        .and_then(|header| header.to_str().ok())
                        != Some("Bearer test-token")
                    {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    let title = match stage.load(Ordering::Relaxed) {
                        0 => "first",
                        1 => "updated",
                        2 => {
                            return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "1")])
                                .into_response();
                        }
                        3 => {
                            tokio::time::sleep(Duration::from_secs(3)).await;
                            "too late"
                        }
                        _ => "recovered",
                    };
                    let record = json!({"id":1, "title":title});
                    Json(json!({"items":[&record, &record]})).into_response()
                },
            ),
        )
        .with_state(stage.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });

    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path();
    let fixtures = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/official/http_json_poller"
    ));
    fs::copy(fixtures.join("plugin.yaml"), directory.join("plugin.yaml")).unwrap();
    fs::copy(
        env!("CARGO_BIN_EXE_bowero-source-plugin"),
        directory.join("bowero-source-plugin"),
    )
    .unwrap();
    let pipeline = json!({
        "version":1,"id":"official_http",
        "sources":{"http":{
            "type":"external","manifest":"plugin.yaml","config":{
                "url":format!("http://{address}/items"),"items_pointer":"/items","id_pointer":"/id",
                "token":"${secret:TEST_HTTP_TOKEN}","poll_interval_seconds":1,"timeout_seconds":1
            }
        }},
        "sinks":{"sqlite":{"type":"sqlite","path":"output.db"}}
    });
    fs::write(directory.join("pipeline.yaml"), pipeline.to_string()).unwrap();
    let spawn = || {
        tokio::process::Command::new(env!("CARGO_BIN_EXE_bowero"))
            .current_dir(directory)
            .args(["run", "pipeline.yaml", "--state-dir", "state"])
            .env("TEST_HTTP_TOKEN", "test-token")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap()
    };
    let count = || -> Option<i64> {
        let db = Connection::open_with_flags(
            directory.join("output.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .ok()?;
        db.query_row(
            "SELECT count(*) FROM records WHERE data_type='http.json.v1'",
            [],
            |row| row.get(0),
        )
        .ok()
    };
    let error_code = || -> Option<Option<String>> {
        let db = Connection::open_with_flags(
            directory.join("state/runtime.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .ok()?;
        db.query_row(
            "SELECT error_code FROM sources WHERE id='http'",
            [],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten()
    };
    let mut child = spawn();
    wait_for("initial data", || count() == Some(1)).await;
    stage.store(1, Ordering::Relaxed);
    wait_for("updated data", || count() == Some(2)).await;
    stage.store(2, Ordering::Relaxed);
    wait_for("rate limit", || {
        error_code().flatten().as_deref() == Some("rate_limited")
    })
    .await;
    stage.store(3, Ordering::Relaxed);
    wait_for("timeout", || {
        error_code().flatten().as_deref() == Some("upstream_unavailable")
    })
    .await;
    assert_eq!(count(), Some(2));
    stage.store(4, Ordering::Relaxed);
    wait_for("recovered data", || {
        count() == Some(3) && error_code() == Some(None)
    })
    .await;
    child.kill().await.unwrap();
    let mut restarted = spawn();
    stage.store(2, Ordering::Relaxed);
    wait_for("status after restart", || {
        error_code().flatten().as_deref() == Some("rate_limited")
    })
    .await;
    stage.store(4, Ordering::Relaxed);
    wait_for("successful poll after restart", || {
        error_code() == Some(None)
    })
    .await;
    assert_eq!(count(), Some(3));
    restarted.kill().await.unwrap();
    server.abort();
}

async fn wait_for(description: &str, mut ready: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("Timed out waiting for {description}"));
}
