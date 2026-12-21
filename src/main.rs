use business_integration_simulator::{
    MAX_BYTES, app, dashboard_app, import_openapi, load_with_contract,
};
use clap::Parser;
use std::{
    fs::File,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
    process::ExitCode,
};

#[derive(Parser)]
#[command(name = "bis", version, about)]
struct Args {
    /// Path to a schema 1, 2 or 3 YAML scenario
    #[arg(
        long,
        required_unless_present = "import_openapi",
        conflicts_with = "import_openapi"
    )]
    config: Option<PathBuf>,
    /// Generate an editable managed scenario from a local OpenAPI file
    #[arg(long,requires="output",conflicts_with_all=["openapi","strict"])]
    import_openapi: Option<PathBuf>,
    /// New file to create, never overwrite
    #[arg(long, requires = "import_openapi")]
    output: Option<PathBuf>,
    /// Supply a local request contract instead of the embedded snapshot
    #[arg(long)]
    openapi: Option<PathBuf>,
    /// Reject request contract violations with HTTP 422
    #[arg(long)]
    strict: bool,
    /// Serve /dashboard and expose stored records for trusted local inspection
    #[arg(long, conflicts_with = "import_openapi")]
    dashboard: bool,
    /// IPv4 listen address. Use 0.0.0.0 inside a container for port forwarding.
    #[arg(long, default_value_t = Ipv4Addr::LOCALHOST)]
    bind: Ipv4Addr,
    /// Listen port (0 selects an available port)
    #[arg(long, default_value_t = 8080)]
    port: u16,
}

fn read(file: &std::path::Path) -> Result<String, String> {
    let mut text = String::new();
    File::open(file)
        .and_then(|f| f.take((MAX_BYTES + 1) as u64).read_to_string(&mut text))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(text)
}

async fn run(args: Args) -> Result<(), String> {
    if let (Some(input), Some(output)) = (args.import_openapi, args.output) {
        let document =
            import_openapi(&read(&input)?).map_err(|e| format!("{}: {e}", input.display()))?;
        return File::create_new(&output)
            .and_then(|mut file| file.write_all(document.as_bytes()))
            .map_err(|e| format!("{}: {e}", output.display()));
    }
    let file = args.config.ok_or("missing --config")?;
    let path = file.display();
    let external = args.openapi.as_deref().map(read).transpose()?;
    let scenario = load_with_contract(&read(&file)?, external.as_deref(), args.strict)
        .map_err(|e| format!("{path}: {e}"))?;
    for warning in scenario.warnings() {
        eprintln!("{path}: warning: {warning}");
    }

    let router = if args.dashboard {
        dashboard_app(scenario)?
    } else {
        app(scenario)
    };
    let bind = SocketAddrV4::new(args.bind, args.port);
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|e| format!("cannot bind {bind}: {e}"))?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    println!("Listening on http://{address}");
    axum::serve(listener, router)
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
