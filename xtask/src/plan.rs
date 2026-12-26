//! Only these commands can be launched. A saved report never supplies executable text.
use clap::{Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Subcommand, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    /// Check formatting and compile all application targets.
    Quick,
    /// Check the runner and documentation without the application build.
    Tooling,
    /// Check documentation consistency and validate the bundled scenarios.
    Docs,
    /// Run a focused Rust test selection.
    Feature { name: Feature },
    /// Select checks for local edits and optionally a branch diff.
    Affected {
        #[arg(long)]
        base: Option<String>,
    },
    /// Exercise all local suites except the reference-host benchmark.
    Regression,
    /// Add performance budgets. Never publishes anything.
    Release,
    /// Retry the last failed and blocked suites with fresh prerequisites.
    Failed,
}

impl Profile {
    pub fn label(&self) -> String {
        match self {
            Profile::Feature { name } => format!(
                "feature {}",
                name.to_possible_value().expect("feature value").get_name()
            ),
            Profile::Affected { .. } => "affected".into(),
            other => format!("{other:?}").to_lowercase(),
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Feature {
    Config,
    Http,
    Openapi,
    Workflow,
    Messaging,
    Rules,
    Transformations,
    Scripting,
    Projects,
    Designer,
    Dashboard,
    Workspace,
    Shared,
    Resilience,
}

#[derive(Debug)]
pub struct Suite {
    pub id: &'static str,
    pub program: String,
    pub args: Vec<String>,
    pub directory: &'static str,
    pub requires: Option<&'static str>,
    pub tests: bool,
}

impl Suite {
    pub fn new(id: &'static str, program: &str, args: &[&str]) -> Self {
        Self {
            id,
            program: program.into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            directory: ".",
            requires: None,
            tests: false,
        }
    }
    fn needs(mut self, id: &'static str) -> Self {
        self.requires = Some(id);
        self
    }
    fn amqp(mut self) -> Self {
        self.directory = "experiments/amqp";
        self.needs("amqp-probe")
    }
}

fn cargo(id: &'static str, args: &[&str]) -> Suite {
    let mut suite = Suite::new(id, "cargo", args);
    suite.tests = args[0] == "test";
    suite
}

fn feature(name: Feature) -> Suite {
    use Feature::*;
    let (target, filter) = match name {
        Config => ("config", ""),
        Openapi => ("openapi", ""),
        Http => ("http", ""),
        Projects => ("", "project::"),
        Scripting => ("", "script"),
        Transformations => ("", "transform"),
        Workflow => ("", "workflow"),
        Messaging => ("", "messaging"),
        Rules => ("http", "rules::"),
        Designer => ("http", "designer::"),
        Dashboard => ("http", "dashboard::"),
        Workspace => ("http", "workspace::"),
        Shared => ("http", "shared::"),
        Resilience => ("http", "resilience::"),
    };
    let mut args = vec!["test", "--locked"];
    if !target.is_empty() {
        args.extend(["--test", target]);
    }
    if !filter.is_empty() {
        args.push(filter);
    }
    let id = match name {
        Config => "config",
        Http => "http",
        Openapi => "openapi",
        Workflow => "workflow",
        Messaging => "messaging",
        Rules => "rules",
        Transformations => "transformations",
        Scripting => "scripting",
        Projects => "projects",
        Designer => "designer",
        Dashboard => "dashboard",
        Workspace => "workspace",
        Shared => "shared",
        Resilience => "resilience",
    };
    cargo(id, &args)
}

pub fn python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

pub fn pika(root: &Path) -> String {
    let local = root.join(if cfg!(windows) {
        "local/amqp-venv/Scripts/python.exe"
    } else {
        "local/amqp-venv/bin/python"
    });
    if local.is_file() {
        local.to_string_lossy().into_owned()
    } else {
        python().into()
    }
}

pub fn plan(profile: &Profile, root: &Path, version: &str) -> Vec<Suite> {
    let py = python();
    let docs = Suite::new("documentation", py, &["-B", "scripts/check_docs.py"]);
    let build = cargo("build", &["build", "--locked", "--release"]);
    let examples = Suite::new(
        "examples",
        py,
        &["-B", "scripts/check_docs.py", "--examples"],
    )
    .needs("build");
    match profile {
        Profile::Quick => {
            return vec![
                cargo("format", &["fmt", "--all", "--", "--check"]),
                cargo("check", &["check", "--locked", "--all-targets"]),
            ];
        }
        Profile::Feature { name } => {
            let mut selected = feature(*name);
            selected.id = "feature";
            return vec![selected];
        }
        Profile::Docs => return vec![docs, build, examples],
        Profile::Failed => unreachable!("retry must resolve the previous profile first"),
        _ => (),
    }
    let manifest = "xtask/Cargo.toml";
    let mut suites = vec![
        cargo(
            "tool-format",
            &["fmt", "--manifest-path", manifest, "--", "--check"],
        ),
        cargo(
            "tool-lint",
            &[
                "clippy",
                "--manifest-path",
                manifest,
                "--locked",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
        ),
        cargo(
            "tool-tests",
            &["test", "--manifest-path", manifest, "--locked"],
        ),
        Suite::new("docs-tests", py, &["-B", "scripts/test_docs.py"]),
        Suite::new("graph-tests", py, &["-B", "scripts/test_graph.py"]),
        docs,
    ];
    if matches!(profile, Profile::Tooling) {
        return suites;
    }
    let binary = if cfg!(windows) {
        "target/release/bis.exe"
    } else {
        "target/release/bis"
    };
    let probe = format!("../../{binary}");
    let python = pika(root);
    suites.extend([
        cargo("format", &["fmt", "--all", "--", "--check"]),
        cargo(
            "lint",
            &[
                "clippy",
                "--locked",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
        ),
        cargo("rust-tests", &["test", "--locked"]),
        Suite::new("release-gates", py, &["-B", "scripts/test_release.py"]),
        build,
        examples,
        Suite::new(
            "amqp-probe",
            "dotnet",
            &[
                "build",
                "experiments/amqp/dotnet/Probe.csproj",
                "--no-restore",
            ],
        )
        .needs("build"),
        Suite::new(
            "amqp-lifecycle",
            &python,
            &["-B", "lifecycle.py", &probe, "-v"],
        )
        .amqp(),
        Suite::new(
            "amqp-clients",
            &python,
            &["-B", "compare.py", "--bis", &probe],
        )
        .amqp(),
        Suite::new("package-browser", py, &["-B", "scripts/package.py"]).needs("build"),
        Suite::new(
            "docker-build",
            "docker",
            &["build", "--tag", &format!("bis:{version}"), "."],
        ),
        cargo(
            "docker-test",
            &[
                "test",
                "--locked",
                "--test",
                "http",
                "docker::image_contract",
                "--",
                "--ignored",
                "--exact",
            ],
        )
        .needs("docker-build"),
    ]);
    // A retry only selects known IDs. It never interprets saved arguments.
    if matches!(profile, Profile::Affected { .. }) {
        suites.push(cargo("check", &["check", "--locked", "--all-targets"]));
        suites.extend(Feature::value_variants().iter().copied().map(feature));
    }
    if matches!(profile, Profile::Release) {
        suites.push(
            Suite::new(
                "performance",
                py,
                &["-B", "scripts/benchmark.py", binary, "--check"],
            )
            .needs("build"),
        );
    }
    suites
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_is_a_strict_superset_with_ordered_prerequisites() {
        let ids = |profile| {
            let mut ids = Vec::new();
            for s in plan(&profile, Path::new("."), "1.5.0") {
                assert!(!ids.contains(&s.id));
                assert!(s.requires.is_none_or(|id| ids.contains(&id)));
                ids.push(s.id);
            }
            ids
        };
        let regression = ids(Profile::Regression);
        let release = ids(Profile::Release);
        assert!(release.starts_with(&regression));
        assert_eq!(release.last(), Some(&"performance"));
        assert!(!regression.contains(&"performance"));
        assert!(regression.contains(&"docker-test"));
        assert!(regression.contains(&"amqp-clients"));
    }
}
