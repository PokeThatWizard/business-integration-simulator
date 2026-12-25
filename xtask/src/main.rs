//! Local developer commands. No release credentials or remote writes.
mod plan;
mod report;
use clap::{Parser, Subcommand};
use plan::Profile;
use report::{Format, Report};
use std::{
    fs::{self, File},
    path::Path,
    process::{Command, ExitCode},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Parser)]
#[command(
    name = "cargo xtask",
    bin_name = "cargo xtask",
    about = "BIS developer checks"
)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Show the working revision and last completed verification.
    Status,
    /// Probe local tools. Use --full for regression prerequisites.
    Doctor {
        #[arg(long)]
        full: bool,
    },
    /// Execute a local profile. Failures are retained under target/engineering.
    Verify {
        #[command(subcommand)]
        profile: Profile,
        #[arg(long, global = true, value_enum, default_value = "text")]
        format: Format,
    },
    /// Show the last completed run and return its outcome.
    Report {
        #[arg(long, value_enum, default_value = "text")]
        format: Format,
    },
}

fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{program}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn revision() -> Result<(String, bool), String> {
    Ok((
        output("git", &["rev-parse", "HEAD"])?,
        !output("git", &["status", "--porcelain"])?.is_empty(),
    ))
}

fn doctor(root: &Path, full: bool) -> bool {
    let mut ok = true;
    let mut check = |id: &str, required: bool, result: Result<String, String>| {
        let state = if result.is_ok() {
            "OK"
        } else if required {
            ok = false;
            "MISSING"
        } else {
            "OPTIONAL"
        };
        let msg = result.unwrap_or_else(|e| e);
        println!(
            "{state:9} {id:14} {}",
            msg.lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(120)
                .collect::<String>()
        );
    };
    for tool in ["rustc", "cargo", "rustfmt", "git"] {
        check(tool, true, output(tool, &["--version"]));
    }
    check("clippy", full, output("cargo", &["clippy", "--version"]));
    check(
        "python",
        full,
        output(
            plan::python(),
            &["-c", "import sys,tomllib; print(sys.version.split()[0])"],
        ),
    );
    check(
        "pika",
        full,
        output(
            &plan::pika(root),
            &[
                "-c",
                "import pika,sys; print(pika.__version__); sys.exit(pika.__version__!='1.3.2')",
            ],
        ),
    );
    check(
        "dotnet",
        full,
        output("dotnet", &["--version"]).and_then(|v| {
            if v.starts_with("10.") {
                Ok(v)
            } else {
                Err("need SDK 10".into())
            }
        }),
    );
    check(
        "probe",
        full,
        if root
            .join("experiments/amqp/dotnet/bin/Debug/net10.0/Probe.dll")
            .is_file()
        {
            Ok("Probe.dll".into())
        } else {
            Err("build experiments/amqp/dotnet/Probe.csproj".into())
        },
    );
    check(
        "node",
        full,
        output(
            "node",
            &[
                "-e",
                "console.log(process.version);process.exit(+process.versions.node.split('.')[0]<22?1:0)",
            ],
        ),
    );
    check(
        "browser",
        full,
        output(
            "node",
            &[
                "-e",
                r#"const p=require('./local/browser/node_modules/playwright-core'); p.chromium.launch({channel:process.platform==='win32'?'msedge':'chrome'}).then(async b=>{console.log(b.version()); await b.close()}).catch(e=>{console.error(e.message);process.exitCode=1})"#,
            ],
        ),
    );
    check(
        "docker",
        full,
        output(
            "docker",
            &["version", "--format", "{{.Server.Os}} {{.Server.Version}}"],
        )
        .and_then(|v| {
            if v.starts_with("linux ") {
                Ok(v)
            } else {
                Err("need Linux containers".into())
            }
        }),
    );
    ok
}

fn run() -> Result<bool, Box<dyn std::error::Error>> {
    let args = Cli::parse();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask has a parent");
    std::env::set_current_dir(root)?;
    let dir = root.join("target/engineering");
    match args.command {
        Action::Doctor { full } => return Ok(doctor(root, full)),
        Action::Report { format } => {
            let report = Report::latest(&dir)?;
            println!("{}", report.render(format));
            return Ok(report.passed());
        }
        _ => (),
    }
    let metadata: serde_json::Value = serde_json::from_str(&output(
        "cargo",
        &["metadata", "--format-version", "1", "--locked", "--no-deps"],
    )?)?;
    let version = metadata["packages"][0]["version"]
        .as_str()
        .ok_or("missing BIS version")?
        .to_owned();
    let (head, dirty) = revision()?;
    let Action::Verify { profile, format } = args.command else {
        println!(
            "BIS {version} | {head} | {}",
            if dirty { "modified" } else { "clean" }
        );
        match Report::latest(&dir) {
            Ok(r) => println!(
                "Last completed {}{} at {} | {}{}",
                r.profile.label(),
                if r.retry { " retry" } else { "" },
                r.revision,
                if r.passed() { "PASS" } else { "FAIL" },
                if r.dirty || dirty || head != r.revision {
                    " (historical result only)"
                } else {
                    ""
                }
            ),
            Err(e) => println!("{e}"),
        }
        return Ok(true);
    };
    fs::create_dir_all(&dir)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("runner.lock"))?;
    lock.try_lock()
        .map_err(|e| format!("cannot acquire verification lock: {e}"))?;
    let retry = matches!(profile, Profile::Failed);
    let (profile, suites) = if retry {
        let previous = Report::latest(&dir)?;
        let plan = previous.retry_plan(plan::plan(&previous.profile, root, &version))?;
        (previous.profile, plan)
    } else {
        let suites = plan::plan(&profile, root, &version);
        (profile, suites)
    };
    let run = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_nanos()
        .to_string();
    let folder = dir.join(&run);
    fs::create_dir(&folder)?;
    let mut report = Report::new(profile, retry, version, head, dirty, run);
    report.execute(root, &folder, suites)?;
    report.save(&dir)?;
    println!("{}", report.render(format));
    Ok(report.passed())
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}
