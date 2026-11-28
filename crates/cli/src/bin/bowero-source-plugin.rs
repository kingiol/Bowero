use bowero_runtime::run_source_plugin;
use std::process::ExitCode;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match (args.next(), args.next()) {
        (Some(flag), None) if flag == "--version" => {
            println!("bowero-source-plugin {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        (Some(kind), None) => match run_source_plugin(kind).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("Expected one official Source type");
            ExitCode::from(2)
        }
    }
}
