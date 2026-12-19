use business_integration_simulator::{MAX_BYTES, app, load};
use clap::Parser;
use std::{fs::File, io::Read, path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(name = "bis", version, about)]
struct Args {
    /// Path to a schema 1 YAML scenario
    #[arg(long)]
    config: PathBuf,
    /// Loopback port (0 selects an available port)
    #[arg(long, default_value_t = 8080)]
    port: u16,
}

async fn run(args: Args) -> Result<(), String> {
    let path = args.config.display();
    let mut text = String::new();
    File::open(&args.config)
        .and_then(|f| f.take((MAX_BYTES + 1) as u64).read_to_string(&mut text))
        .map_err(|e| format!("{path}: {e}"))?;
    let scenario = load(&text).map_err(|e| format!("{path}: {e}"))?;
    for warning in scenario.warnings() {
        eprintln!("{path}: warning: {warning}");
    }

    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, args.port))
        .await
        .map_err(|e| format!("cannot bind 127.0.0.1:{}: {e}", args.port))?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    println!("Listening on http://{address}");
    axum::serve(listener, app(scenario))
        .await
        .map_err(|e| e.to_string())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run(Args::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("bis: {message}");
            ExitCode::FAILURE
        }
    }
}
