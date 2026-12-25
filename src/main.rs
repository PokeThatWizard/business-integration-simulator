mod maintenance;
use business_integration_simulator::{
    MAX_BYTES, TransformPolicy, Workspace, WorkspaceOptions, import_openapi,
    update_openapi_with_transforms,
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
#[command(
    name = "bis",
    version,
    about,
    subcommand_negates_reqs = true,
    args_conflicts_with_subcommands = true
)]
// Docker supplies --bind through its entry point even for offline commands.
#[command(group(clap::ArgGroup::new("script_check")
    .args(["check_script","fixtures"]).multiple(true)
    .conflicts_with_all([
        "script","allow_transform","config","validate","backup_to","restore_to",
        "metrics","json_logs","shared","import_openapi","update_openapi","output",
        "openapi","strict","port","dashboard","catalog","catalog_webhooks",
        "history_limit","history_ttl_seconds","database","database_limit_mib","amqp_port"
    ])))]
struct Args {
    #[command(subcommand)]
    command: Option<ProjectCommand>,
    /// Register and approve a local script snapshot. Repeat for more.
    #[arg(
        long,
        requires = "config",
        conflicts_with = "import_openapi",
        value_name = "FILE"
    )]
    script: Vec<PathBuf>,
    /// Compile a script and print the typed contract and exact pin.
    #[arg(long, value_name = "FILE")]
    check_script: Option<PathBuf>,
    /// Run input/expected pairs with --check-script.
    #[arg(long, requires = "check_script", value_name = "FILE")]
    fixtures: Option<PathBuf>,
    /// List bundled transformation contracts as JSON and exit.
    #[arg(long, exclusive = true)]
    list_transforms: bool,
    /// Approve one exact built-in transformation for this workspace. Repeat for more.
    #[arg(long, requires = "config", value_name = "NAME@VERSION")]
    allow_transform: Vec<String>,
    /// Path to a schema 1, 2, 3, 4 or 5 YAML scenario
    #[arg(
        long,
        required_unless_present_any = ["import_openapi","generate_key","init_shared","list_transforms","check_script"],
        conflicts_with = "import_openapi"
    )]
    config: Option<PathBuf>,
    /// Check the configuration and startup options without opening a database or listener
    #[arg(long,requires="config",conflicts_with_all=["update_openapi","output","backup_to","restore_to"])]
    validate: bool,
    /// Copy an offline --database workspace to a new, verified backup
    #[arg(long,requires_all=["config","database"],conflicts_with_all=["restore_to","output","update_openapi"])]
    backup_to: Option<PathBuf>,
    /// Restore a --database backup to a new workspace file
    #[arg(long,requires_all=["config","database"],conflicts_with_all=["output","update_openapi"])]
    restore_to: Option<PathBuf>,
    /// Enable aggregate metrics on GET /admin/v1/metrics for managed scenarios
    #[arg(long, requires = "config", conflicts_with = "update_openapi")]
    metrics: bool,
    /// Emit redacted JSON request and interaction diagnostics to stderr
    #[arg(long, requires = "config", conflicts_with = "update_openapi")]
    json_logs: bool,
    /// Print a new simulator key and its SHA-256 digest as JSON
    #[arg(long, exclusive = true)]
    generate_key: bool,
    /// Create a new shared policy and print its administrator key once
    #[arg(long, exclusive = true)]
    init_shared: Option<PathBuf>,
    /// Require simulator credentials using this local JSON policy
    #[arg(long, requires = "config", conflicts_with = "update_openapi")]
    shared: Option<PathBuf>,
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
    /// Enable AMQP 0-9-1 on 127.0.0.1 (0 chooses a free port). Set BIS_AMQP_PASSWORD locally.
    #[arg(long,requires="config",conflicts_with_all=["update_openapi","backup_to","restore_to"])]
    amqp_port: Option<u16>,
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

#[derive(clap::Subcommand)]
enum ProjectCommand {
    /// Create a new synthetic reporting project directory.
    Init { directory: PathBuf },
    /// Refresh bis.lock after reviewing local edits.
    Lock { directory: PathBuf },
    /// Validate a project directory or archive offline.
    Validate { path: PathBuf },
    /// Show file hashes and required transformation IDs without execution.
    Inspect { path: PathBuf },
    /// Write a new canonical .bisproj archive.
    Package {
        directory: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Run ordered offline replay plans in isolated workspaces.
    Test {
        path: PathBuf,
        #[arg(long, value_name = "EXACT_ID")]
        allow_transform: Vec<String>,
    },
    /// Serve a project in memory.
    Run {
        path: PathBuf,
        #[arg(long, value_name = "EXACT_ID")]
        allow_transform: Vec<String>,
        #[arg(long,default_value_t=Ipv4Addr::LOCALHOST)]
        bind: Ipv4Addr,
        #[arg(long, default_value_t = 8080)]
        port: u16,
        #[arg(long)]
        dashboard: bool,
        #[arg(long)]
        amqp_port: Option<u16>,
    },
}

async fn project(command: ProjectCommand) -> Result<(), String> {
    use business_integration_simulator::Project;
    match command {
        ProjectCommand::Init { directory } => Project::init(&directory)?,
        ProjectCommand::Lock { directory } => Project::lock(&directory)?,
        ProjectCommand::Validate { path } | ProjectCommand::Inspect { path } => {
            println!("{}", Project::open(&path)?.inspect())
        }
        ProjectCommand::Package { directory, output } => {
            Project::open(&directory)?.package(&output)?
        }
        ProjectCommand::Test {
            path,
            allow_transform,
        } => println!("{}", Project::open(&path)?.test(&allow_transform).await?),
        ProjectCommand::Run {
            path,
            allow_transform,
            bind,
            port,
            dashboard,
            amqp_port,
        } => {
            let workspace = Project::open(&path)?.workspace(&allow_transform, dashboard)?;
            let password = if amqp_port.is_some() {
                Some(
                    std::env::var("BIS_AMQP_PASSWORD")
                        .map_err(|_| "set BIS_AMQP_PASSWORD to enable local AMQP")?,
                )
            } else {
                None
            };
            return serve(workspace, bind, port, amqp_port, password).await;
        }
    }
    Ok(())
}

async fn run(args: Args) -> Result<(), String> {
    if let Some(command) = args.command {
        return project(command).await;
    }
    if args.list_transforms {
        println!(
            "{}",
            serde_json::to_string_pretty(&TransformPolicy::bundled()).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if let Some(path) = args.check_script {
        let fixtures = args.fixtures.as_deref().map(read).transpose()?;
        let report =
            business_integration_simulator::check_script(&read(&path)?, fixtures.as_deref())
                .map_err(|e| format!("{}: {e}", path.display()))?;
        println!("{report}");
        return Ok(());
    }
    let mut transforms = TransformPolicy::new(&args.allow_transform)?;
    for path in &args.script {
        transforms
            .register_script(&read(path)?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    if args.generate_key || args.init_shared.is_some() {
        let (key, hash) = business_integration_simulator::generate_key()?;
        if let Some(path) = args.init_shared {
            let policy = serde_json::json!({"users":[{"name":"admin","role":"admin","key_sha256":hash}],
                "instances_per_user":4,"requests_per_minute":600,"instance_ttl_seconds":86400,"destinations":[]});
            let text = serde_json::to_string_pretty(&policy).map_err(|e| e.to_string())?;
            File::create_new(&path)
                .and_then(|mut f| writeln!(f, "{text}"))
                .map_err(|e| format!("{}: {e}", path.display()))?;
            println!("{key}");
        } else {
            println!("{}", serde_json::json!({"key":key,"key_sha256":hash}));
        }
        return Ok(());
    }
    if let Some(output) = args.output {
        let document = if let Some(input) = args.import_openapi {
            import_openapi(&read(&input)?).map_err(|e| format!("{}: {e}", input.display()))?
        } else if let Some(input) = args.update_openapi {
            let file = args.config.ok_or("missing --config")?;
            update_openapi_with_transforms(&read(&file)?, &read(&input)?, &transforms)?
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
    let text = read(&file)?;
    let options = WorkspaceOptions {
        shared: args.shared.as_deref().map(read).transpose()?,
        database: args.database,
        database_limit_mib: args.database_limit_mib,
        history_limit: args.history_limit,
        history_ttl_seconds: args.history_ttl_seconds,
        dashboard: args.dashboard,
        catalog: args.catalog,
        catalog_webhooks: args.catalog_webhooks,
    };
    if let Some(target) = args.backup_to.or(args.restore_to) {
        maintenance::copy_workspace(
            options,
            &target,
            &text,
            external.as_deref(),
            args.strict,
            transforms,
        )?;
        println!("Verified workspace copy: {}", target.display());
        return Ok(());
    }
    if args.validate {
        let warnings = Workspace::validate_with_transforms(
            &text,
            external.as_deref(),
            args.strict,
            options,
            args.metrics,
            transforms,
        )
        .map_err(|e| format!("{path}: {e}"))?;
        for warning in warnings {
            eprintln!("{path}: warning: {warning}");
        }
        println!("Valid configuration: {path}");
        return Ok(());
    }
    let password = if args.amqp_port.is_some() && options.shared.is_none() {
        Some(
            std::env::var("BIS_AMQP_PASSWORD")
                .map_err(|_| "set BIS_AMQP_PASSWORD to enable local AMQP")?,
        )
    } else {
        None
    };
    let workspace = Workspace::open_with_transforms(
        &text,
        external.as_deref(),
        args.strict,
        options,
        transforms,
    )
    .and_then(|workspace| workspace.with_diagnostics(args.metrics, args.json_logs))
    .map_err(|e| format!("{path}: {e}"))?;
    for warning in workspace.warnings() {
        eprintln!("{path}: warning: {warning}");
    }

    serve(workspace, args.bind, args.port, args.amqp_port, password).await
}

async fn serve(
    workspace: Workspace,
    bind: Ipv4Addr,
    port: u16,
    amqp_port: Option<u16>,
    password: Option<String>,
) -> Result<(), String> {
    let bind = SocketAddrV4::new(bind, port);
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|e| format!("cannot bind {bind}: {e}"))?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    let router = if let Some(port) = amqp_port {
        let broker = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|e| format!("cannot bind AMQP: {e}"))?;
        let addr = broker.local_addr().map_err(|e| e.to_string())?;
        let router = workspace.into_router_with_amqp(broker, password)?;
        println!("AMQP listening on {addr}");
        router
    } else {
        workspace.into_router()?
    };
    println!("Listening on http://{address}");
    let (begin, drain) = tokio::sync::oneshot::channel();
    let serving = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = drain.await;
        })
        .into_future();
    tokio::pin!(serving);
    tokio::select! {
        result=&mut serving=>return result.map_err(|e|e.to_string()),
        stopped=shutdown_signal()=>stopped.map_err(|e|format!("cannot wait for shutdown: {e}"))?,
    }
    let _ = begin.send(());
    tokio::time::timeout(std::time::Duration::from_secs(8), serving)
        .await
        .map_err(|_| "shutdown drain timed out".to_string())?
        .map_err(|e| e.to_string())
}

async fn shutdown_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            result=tokio::signal::ctrl_c()=>result,
            _=terminate.recv()=>Ok(()),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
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
