use bowero_runtime::{LoadedPipeline, Registry, Runtime};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let config = args.next().ok_or("expected a Pipeline path")?;
    let mut state_dir = PathBuf::from(".state");
    let mut once = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--once") => once = true,
            Some("--state-dir") => {
                state_dir = args.next().ok_or("expected a state directory")?.into()
            }
            _ => return Err("unknown argument".into()),
        }
    }
    let pipeline = LoadedPipeline::load(config, Registry::default())?;
    let runtime = Runtime::open(pipeline, state_dir)?;
    runtime.start(once).await?;
    tokio::select! {
        result = runtime.wait() => result?,
        _ = tokio::signal::ctrl_c() => runtime.shutdown().await?,
    }
    Ok(())
}
