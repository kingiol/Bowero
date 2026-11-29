use axum::{Json, Router, extract::State, http::StatusCode, response::IntoResponse, routing::get};
use rusqlite::Connection;
use serde_json::{Value, json};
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
                        2 | 3 => {
                            return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "1")])
                                .into_response();
                        }
                        4 => {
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
        .route(
            "/peer",
            get(|State(stage): State<Arc<AtomicUsize>>| async move {
                let title = if stage.load(Ordering::Relaxed) < 3 {
                    "first"
                } else {
                    "peer updated"
                };
                Json(json!({"items":[{"id":1, "title":title}]}))
            }),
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
    let source = |path: &str| {
        json!({
            "type":"external","manifest":"plugin.yaml","config":{
                "url":format!("http://{address}/{path}"),"items_pointer":"/items","id_pointer":"/id",
                "token":"${secret:TEST_HTTP_TOKEN}","poll_interval_seconds":1,"timeout_seconds":1
            }
        })
    };
    let pipeline = json!({
        "version":1,"id":"official_http",
        "sources":{"http":source("items"),"peer":source("peer")},
        "sinks":{"sqlite":{"type":"sqlite","path":"output.db"}}
    });
    fs::write(directory.join("pipeline.yaml"), pipeline.to_string()).unwrap();
    let control_address = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let spawn = || {
        tokio::process::Command::new(env!("CARGO_BIN_EXE_bowero"))
            .current_dir(directory)
            .args(["serve", "pipeline.yaml", "--state-dir", "state", "--listen"])
            .arg(control_address.to_string())
            .env("TEST_HTTP_TOKEN", "test-token")
            .env("BOWERO_CONTROL_TOKEN", "test-control-token")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap()
    };
    let count = |source: &str| -> Option<i64> {
        let db = Connection::open_with_flags(
            directory.join("output.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .ok()?;
        db.query_row(
            "SELECT count(*) FROM records WHERE data_type='http.json.v1' AND source_instance_id=?1",
            [source],
            |row| row.get(0),
        )
        .ok()
    };
    let client = reqwest::Client::new();
    let status = || async {
        client
            .get(format!("http://{control_address}/v1/status"))
            .bearer_auth("test-control-token")
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .json::<Value>()
            .await
            .ok()
    };
    let degraded = |error: &'static str| async move {
        status().await.is_some_and(|status| {
            status["phase"] == "degraded"
                && status["sources"]["http"]["error_code"] == error
                && status["sources"]["peer"]["last_accepted_at"].is_string()
                && status["sources"]["peer"]["error_code"].is_null()
        })
    };
    let rate_limited = || degraded("rate_limited");
    let running = || async {
        status()
            .await
            .is_some_and(|status| status["phase"] == "running")
    };
    let mut child = spawn();
    wait_for(
        "independent records from the same upstream ID and payload",
        || async { count("http") == Some(1) && count("peer") == Some(1) },
    )
    .await;
    stage.store(1, Ordering::Relaxed);
    wait_for("updated data", || async { count("http") == Some(2) }).await;
    stage.store(2, Ordering::Relaxed);
    wait_for("degraded phase after rate limit", rate_limited).await;
    stage.store(3, Ordering::Relaxed);
    wait_for("healthy Source delivery during rate limit", || async {
        count("peer") == Some(2) && rate_limited().await
    })
    .await;
    stage.store(4, Ordering::Relaxed);
    wait_for("timeout", || degraded("upstream_unavailable")).await;
    assert_eq!(count("http"), Some(2));
    stage.store(5, Ordering::Relaxed);
    wait_for("recovered data and running phase", || async {
        count("http") == Some(3) && running().await
    })
    .await;
    child.kill().await.unwrap();
    stage.store(2, Ordering::Relaxed);
    let mut restarted = spawn();
    wait_for("status after restart", rate_limited).await;
    stage.store(5, Ordering::Relaxed);
    wait_for("successful poll after restart", running).await;
    assert_eq!(count("http"), Some(3));
    assert_eq!(count("peer"), Some(2));
    restarted.kill().await.unwrap();
    server.abort();
}

async fn wait_for(description: &str, mut ready: impl AsyncFnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !ready().await {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("Timed out waiting for {description}"));
}
