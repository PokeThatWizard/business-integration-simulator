use business_integration_simulator::{MAX_BYTES, app, load};
use clap::Parser;
use std::{
    fs::File,
    io::Read,
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
    process::ExitCode,
};

#[derive(Parser)]
#[command(name = "bis", version, about)]
struct Args {
    /// Path to a schema 1, 2 or 3 YAML scenario
    #[arg(long)]
    config: PathBuf,
    /// IPv4 listen address. Use 0.0.0.0 inside a container for port forwarding.
    #[arg(long, default_value_t = Ipv4Addr::LOCALHOST)]
    bind: Ipv4Addr,
    /// Listen port (0 selects an available port)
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

    let bind = SocketAddrV4::new(args.bind, args.port);
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|e| format!("cannot bind {bind}: {e}"))?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    println!("Listening on http://{address}");
    axum::serve(listener, app(scenario))
        .await
        .map_err(|e| e.to_string())
}

#[tokio::main(worker_threads = 2)]
async fn main() -> ExitCode {
    match run(Args::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("bis: {message}");
            ExitCode::FAILURE
        }
    }
}
