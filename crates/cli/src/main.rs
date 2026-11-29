use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use bowero_runtime::{
    Error, LoadedPipeline, RecordFeed, Registry, Result, Runtime, Transition, retry_delivery,
};
use clap::{Parser, Subcommand};
use serde::Deserialize;
use serde_json::json;
use std::{io::Write, net::SocketAddr, path::PathBuf, process::ExitCode, sync::Arc};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Validate {
        config: PathBuf,
    },
    Run {
        config: PathBuf,
        #[arg(long)]
        once: bool,
        #[arg(long, default_value = ".state")]
        state_dir: PathBuf,
    },
    Serve {
        config: PathBuf,
        #[arg(long, default_value = ".state")]
        state_dir: PathBuf,
        #[arg(long, default_value = "127.0.0.1:7788")]
        listen: SocketAddr,
        #[arg(long)]
        no_start: bool,
        /// Report the bound address on stdout and shut down when stdin closes.
        #[arg(long)]
        supervised: bool,
        /// Expose committed records from this named SQLite Sink on the control interface.
        #[arg(long)]
        records_sink: Option<String>,
    },
    Deliveries {
        #[command(subcommand)]
        command: DeliveryCommand,
    },
}

#[derive(Subcommand)]
enum DeliveryCommand {
    Retry {
        delivery_id: String,
        #[arg(long, default_value = ".state")]
        state_dir: PathBuf,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    match execute(Cli::parse().command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(if error.code == "invalid_config" { 2 } else { 1 })
        }
    }
}

async fn execute(command: Command) -> Result<()> {
    match command {
        Command::Validate { config } => {
            LoadedPipeline::load(config, Registry::default())?;
            println!("Pipeline configuration valid");
        }
        Command::Run {
            config,
            once,
            state_dir,
        } => {
            let runtime = runtime(config, state_dir)?;
            runtime.start(once).await?;
            tokio::select! {
                result = runtime.wait() => result?,
                _ = shutdown_signal() => runtime.shutdown().await?,
            }
        }
        Command::Serve {
            config,
            state_dir,
            listen,
            no_start,
            supervised,
            records_sink,
        } => {
            serve(
                config,
                state_dir,
                listen,
                no_start,
                supervised,
                records_sink,
            )
            .await?;
        }
        Command::Deliveries {
            command:
                DeliveryCommand::Retry {
                    delivery_id,
                    state_dir,
                },
        } => {
            retry_delivery(state_dir, &delivery_id)?;
        }
    }
    Ok(())
}

fn runtime(config: PathBuf, state_dir: PathBuf) -> Result<Runtime> {
    Runtime::open(
        LoadedPipeline::load(config, Registry::default())?,
        state_dir,
    )
}

#[derive(Clone)]
struct Server {
    runtime: Arc<Runtime>,
    token: Arc<str>,
    feed: Option<RecordFeed>,
}

async fn serve(
    config: PathBuf,
    state_dir: PathBuf,
    listen: SocketAddr,
    no_start: bool,
    supervised: bool,
    records_sink: Option<String>,
) -> Result<()> {
    if !listen.ip().is_loopback() {
        return Err(Error::new(
            "invalid_config",
            "Control API requires a loopback listen address",
        ));
    }
    let token = std::env::var("BOWERO_CONTROL_TOKEN")
        .ok()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::new("invalid_config", "Missing credential BOWERO_CONTROL_TOKEN"))?;
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .map_err(|_| Error::new("listen_failed", "Could not bind the control listener"))?;
    let runtime = Arc::new(runtime(config, state_dir)?);
    let feed = records_sink
        .as_deref()
        .map(|sink| runtime.record_feed(sink))
        .transpose()?;
    if !no_start {
        runtime.start(false).await?;
    }
    let router = Router::new()
        .route("/healthz", get(|| async { Json(json!({"ready":true})) }))
        .route("/v1/status", get(status))
        .route("/v1/records", get(records))
        .route("/v1/pipeline/start", post(start))
        .route("/v1/pipeline/stop", post(stop))
        .with_state(Server {
            runtime: runtime.clone(),
            token: token.into(),
            feed,
        });
    if supervised {
        let address = listener.local_addr().map_err(|_| {
            Error::new(
                "listen_failed",
                "Could not read the control listener address",
            )
        })?;
        let mut stdout = std::io::stdout().lock();
        writeln!(stdout, "{}", json!({"event":"ready","address":address}))
            .and_then(|()| stdout.flush())
            .map_err(|_| {
                Error::new(
                    "serve_failed",
                    "Could not report control listener readiness",
                )
            })?;
    }
    let result = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            if supervised {
                tokio::select! {
                    _ = shutdown_signal() => {},
                    _ = parent_disconnected() => {},
                }
            } else {
                shutdown_signal().await;
            }
        })
        .await;
    runtime.shutdown().await?;
    result.map_err(|_| Error::new("serve_failed", "Control server stopped unexpectedly"))
}

async fn parent_disconnected() {
    let (notify, closed) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        let _ = notify.send(());
    });
    let _ = closed.await;
}

fn authorized(server: &Server, headers: &HeaderMap) -> bool {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or("");
    if token.len() != server.token.len() {
        return false;
    }
    token
        .bytes()
        .zip(server.token.bytes())
        .fold(0, |diff, (left, right)| diff | (left ^ right))
        == 0
}

fn unauthorized() -> Response {
    response_error(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "Missing or invalid control token",
    )
}

async fn status(State(server): State<Server>, headers: HeaderMap) -> Response {
    if !authorized(&server, &headers) {
        return unauthorized();
    }
    match server.runtime.status() {
        Ok(status) => Json(status).into_response(),
        Err(error) => api_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordQuery {
    cursor: Option<String>,
    limit: Option<usize>,
}

async fn records(
    State(server): State<Server>,
    headers: HeaderMap,
    query: std::result::Result<Query<RecordQuery>, QueryRejection>,
) -> Response {
    if !authorized(&server, &headers) {
        return unauthorized();
    }
    let Some(feed) = server.feed else {
        return response_error(
            StatusCode::NOT_FOUND,
            "record_feed_disabled",
            "No record feed is enabled",
        );
    };
    let Ok(Query(query)) = query else {
        return api_error(Error::new("invalid_config", "Invalid record query"));
    };
    match tokio::task::spawn_blocking(move || {
        feed.page(query.cursor.as_deref(), query.limit.unwrap_or(50))
    })
    .await
    {
        Ok(Ok(page)) => Json(page).into_response(),
        Ok(Err(error)) => api_error(error),
        Err(_) => api_error(Error::new("state_io", "Could not read the record feed")),
    }
}

async fn start(State(server): State<Server>, headers: HeaderMap) -> Response {
    if !authorized(&server, &headers) {
        return unauthorized();
    }
    transition(server.runtime.start(false).await)
}

async fn stop(State(server): State<Server>, headers: HeaderMap) -> Response {
    if !authorized(&server, &headers) {
        return unauthorized();
    }
    transition(server.runtime.stop().await)
}

fn transition(result: Result<Transition>) -> Response {
    match result {
        Ok(Transition::Already) => (StatusCode::OK, Json(json!({"accepted":true}))).into_response(),
        Ok(Transition::Accepted) => {
            (StatusCode::ACCEPTED, Json(json!({"accepted":true}))).into_response()
        }
        Err(error) => api_error(error),
    }
}

fn api_error(error: Error) -> Response {
    let status = match error.code {
        "lifecycle_conflict" => StatusCode::CONFLICT,
        "invalid_config" => StatusCode::BAD_REQUEST,
        "record_cursor_expired" => StatusCode::GONE,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    response_error(status, error.code, &error.message)
}

fn response_error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"code":code,"message":message}))).into_response()
}

async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    if let Ok(mut terminate) = signal(SignalKind::terminate()) {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
    } else {
        let _ = tokio::signal::ctrl_c().await;
    }
}
