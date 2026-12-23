use business_integration_simulator::{
    MAX_BYTES, Workspace, WorkspaceOptions, import_openapi, update_openapi,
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
    /// Replace the embedded contract in a copy of --config, preserving custom rules
    #[arg(long,requires="output",conflicts_with_all=["import_openapi","openapi","strict","dashboard","database","catalog","catalog_webhooks","history_limit","history_ttl_seconds"])]
    update_openapi: Option<PathBuf>,
    /// New file to create, never overwrite
    #[arg(long)]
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
    /// Persist managed scenarios, instances and history in a local SQLite file
    #[arg(long, conflicts_with = "import_openapi")]
    database: Option<PathBuf>,
    /// Maximum SQLite database size in MiB
    #[arg(long,default_value_t=512,value_parser=clap::value_parser!(u32).range(1..=4096),requires="database")]
    database_limit_mib: u32,
    /// Maximum retained interactions per instance
    #[arg(long,default_value_t=256,value_parser=clap::value_parser!(u32).range(1..=1024),conflicts_with="import_openapi")]
    history_limit: u32,
    /// Expire interactions using wall time on access
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..),conflicts_with="import_openapi")]
    history_ttl_seconds: Option<u32>,
    /// Enable trusted scenario management without the dashboard
    #[arg(long, conflicts_with = "import_openapi")]
    catalog: bool,
    /// Enable scenario management including outbound callbacks from saved definitions
    #[arg(long, conflicts_with = "import_openapi")]
    catalog_webhooks: bool,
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
    if let Some(output) = args.output {
        let document = if let Some(input) = args.import_openapi {
            import_openapi(&read(&input)?).map_err(|e| format!("{}: {e}", input.display()))?
        } else if let Some(input) = args.update_openapi {
            let file = args.config.ok_or("missing --config")?;
            update_openapi(&read(&file)?, &read(&input)?)?
        } else {
            return Err("--output requires --import-openapi or --update-openapi".into());
        };
        return File::create_new(&output)
            .and_then(|mut file| file.write_all(document.as_bytes()))
            .map_err(|e| format!("{}: {e}", output.display()));
    }
    let file = args.config.ok_or("missing --config")?;
    let path = file.display();
    let external = args.openapi.as_deref().map(read).transpose()?;
    let workspace = Workspace::open(
        &read(&file)?,
        external.as_deref(),
        args.strict,
        WorkspaceOptions {
            database: args.database,
            database_limit_mib: args.database_limit_mib,
            history_limit: args.history_limit,
            history_ttl_seconds: args.history_ttl_seconds,
            dashboard: args.dashboard,
            catalog: args.catalog,
            catalog_webhooks: args.catalog_webhooks,
        },
    )
    .map_err(|e| format!("{path}: {e}"))?;
    for warning in workspace.warnings() {
        eprintln!("{path}: warning: {warning}");
    }

    let bind = SocketAddrV4::new(args.bind, args.port);
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|e| format!("cannot bind {bind}: {e}"))?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    let router = workspace.into_router()?;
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
