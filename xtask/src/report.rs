use crate::plan::{Profile, Suite};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
    process::{Command, Stdio},
};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, ValueEnum)]
pub enum Format {
    Text,
    Json,
    Markdown,
}

#[derive(Deserialize, Serialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Pass,
    Fail,
    Blocked,
}

#[derive(Deserialize, Serialize)]
struct Check {
    suite: String,
    outcome: Outcome,
    passed_tests: Option<usize>,
    log: Option<String>,
    diagnostic: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub struct Report {
    pub profile: Profile,
    pub retry: bool,
    pub version: String,
    pub revision: String,
    pub dirty: bool,
    pub run: String,
    checks: Vec<Check>,
}

impl Report {
    pub fn new(
        profile: Profile,
        retry: bool,
        version: String,
        revision: String,
        dirty: bool,
        run: String,
    ) -> Self {
        Self {
            profile,
            retry,
            version,
            revision,
            dirty,
            run,
            checks: vec![],
        }
    }

    pub fn passed(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|c| c.outcome == Outcome::Pass)
    }

    pub fn retry_plan(&self, mut plan: Vec<Suite>) -> Result<Vec<Suite>, String> {
        let mut wanted: BTreeSet<_> = self
            .checks
            .iter()
            .filter(|c| c.outcome != Outcome::Pass)
            .map(|c| c.suite.as_str())
            .collect();
        if wanted.is_empty() {
            return Err("no failed suites in latest report".into());
        }
        // Prerequisites always precede their dependents.
        for s in plan.iter().rev() {
            if wanted.contains(s.id)
                && let Some(id) = s.requires
            {
                wanted.insert(id);
            }
        }
        plan.retain(|s| wanted.contains(s.id));
        if plan.len() != wanted.len() {
            return Err("suite definitions changed, rerun full profile".into());
        }
        Ok(plan)
    }

    pub fn execute(&mut self, root: &Path, dir: &Path, suites: Vec<Suite>) -> io::Result<()> {
        for suite in suites {
            let check = if let Some(id) = suite.requires
                && !self
                    .checks
                    .iter()
                    .any(|c| c.suite == id && c.outcome == Outcome::Pass)
            {
                Check {
                    suite: suite.id.to_owned(),
                    outcome: Outcome::Blocked,
                    diagnostic: Some(format!("requires {id}")),
                    passed_tests: None,
                    log: None,
                }
            } else {
                execute(root, dir, suite)?
            };
            self.checks.push(check);
        }
        Ok(())
    }

    pub fn render(&self, format: Format) -> String {
        if matches!(format, Format::Json) {
            let mut data = serde_json::to_value(self).expect("serializable report");
            data["passed"] = self.passed().into();
            return data.to_string();
        }
        let md = matches!(format, Format::Markdown);
        let mut text = format!(
            "{}BIS {} | {}{} | {}{}\n\n",
            if md { "# " } else { "" },
            self.version,
            self.profile.label(),
            if self.retry { " (retry only)" } else { "" },
            self.revision,
            if self.dirty { " (modified)" } else { "" }
        );
        for check in &self.checks {
            let state = match check.outcome {
                Outcome::Pass => "PASS",
                Outcome::Fail => "FAIL",
                Outcome::Blocked => "BLOCKED",
            };
            text.push_str(&format!(
                "{}{state:7} {}",
                if md { "- " } else { "" },
                check.suite
            ));
            if let Some(n) = check.passed_tests {
                text.push_str(&format!(" ({n} passed)"))
            }
            if let Some(note) = &check.diagnostic {
                text.push_str(&format!("  {note}"));
                if let Some(log) = &check.log {
                    text.push_str(&format!("\n  target/engineering/{}/{log}", self.run))
                }
            }
            text.push('\n');
        }
        let result = if self.passed() { "PASS" } else { "FAIL" };
        text.push_str(&format!(
            "\n{result} | {} suite{} | target/engineering/{}/",
            self.checks.len(),
            if self.checks.len() == 1 { "" } else { "s" },
            self.run
        ));
        if !self.passed() {
            text.push_str("\nAfter fixing failures, run cargo xtask verify failed.")
        }
        text
    }

    pub fn save(&self, output: &Path) -> io::Result<()> {
        let dir = output.join(&self.run);
        let json = self.render(Format::Json);
        fs::write(dir.join("report.json"), &json)?;
        fs::write(dir.join("report.md"), self.render(Format::Markdown))?;
        let mut latest = NamedTempFile::new_in(output)?;
        latest.write_all(json.as_bytes())?;
        latest.persist(output.join("latest.json"))?;
        Ok(())
    }

    pub fn latest(output: &Path) -> Result<Self, String> {
        let file = File::open(output.join("latest.json"))
            .map_err(|e| format!("no readable completed report ({e})"))?;
        let report: Self = serde_json::from_reader(file.take(1024 * 1024))
            .map_err(|e| format!("invalid report: {e}"))?;
        if report.checks.is_empty() || matches!(report.profile, Profile::Failed) {
            return Err("invalid report profile or empty results".into());
        }
        Ok(report)
    }
}

fn test_count(path: &Path) -> io::Result<usize> {
    let mut total = 0;
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        if let Some(summary) = line
            .strip_prefix("test result: ok. ")
            .or_else(|| line.strip_prefix("test result: FAILED. "))
            && let Some((count, _)) = summary.split_once(" passed;")
            && let Ok(n) = count.parse::<usize>()
        {
            total += n
        }
    }
    Ok(total)
}

fn tail(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(file.metadata()?.len().saturating_sub(4096)))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let window = String::from_utf8_lossy(&bytes);
    // Keep the actionable line even when a tool appends usage or a long traceback.
    let diagnostic = window.lines().find(|line| {
        let line = line.trim_start();
        line.starts_with("error")
            || line.starts_with("Could not ")
            || line.contains("panicked at")
            || line.contains("... FAILED")
            || line.starts_with("Diff in ")
    });
    let plain = diagnostic
        .unwrap_or(&window)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let start = plain.char_indices().rev().nth(399).map_or(0, |(i, _)| i);
    Ok(plain[start..].chars().filter(|c| !c.is_control()).collect())
}

fn execute(root: &Path, dir: &Path, suite: Suite) -> io::Result<Check> {
    let name = format!("{}.log", suite.id);
    let path = dir.join(&name);
    let mut log = File::create_new(&path)?;
    writeln!(
        log,
        "[{}] {} {:?}",
        suite.directory, suite.program, suite.args
    )?;
    let mut child = Command::new(&suite.program);
    child
        .args(&suite.args)
        .current_dir(root.join(suite.directory))
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?);
    if suite.id == "package-browser" {
        child.env("NODE_PATH", root.join("local/browser/node_modules"));
    }
    if suite.program == "cargo" {
        let target = if suite.id.starts_with("tool-") {
            "target/xtask"
        } else {
            "target"
        };
        child
            .env("CARGO_TARGET_DIR", root.join(target))
            .env("CARGO_TERM_COLOR", "never");
    }
    let status = child.status();
    if let Err(e) = &status {
        writeln!(log, "cannot start {}: {e}", suite.program)?;
    }
    drop(log);
    let passed_tests = if suite.tests {
        Some(test_count(&path)?)
    } else {
        None
    };
    let diagnostic = match status {
        Ok(exit) if !exit.success() => Some(format!("{exit} · {}", tail(&path)?)),
        Err(e) => Some(format!("cannot start {}: {e}", suite.program)),
        Ok(_) if passed_tests == Some(0) => Some("no passing tests selected".into()),
        _ => None,
    };
    Ok(Check {
        suite: suite.id.into(),
        outcome: if diagnostic.is_some() {
            Outcome::Fail
        } else {
            Outcome::Pass
        },
        passed_tests,
        log: Some(name),
        diagnostic,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::plan;

    fn stub() -> Report {
        Report::new(
            Profile::Regression,
            false,
            "1.5.0".into(),
            "abc".into(),
            false,
            "42".into(),
        )
    }

    #[test]
    fn failed_prerequisite_blocks_stale_binary_and_retry_is_scoped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut r = stub();
        let folder = root.join(&r.run);
        fs::create_dir(&folder).unwrap();
        let build = Suite::new("build", "bis-no-such-tool-for-test", &[]);
        let mut examples = Suite::new("examples", "rustc", &["--version"]);
        examples.requires = Some("build");
        let independent = Suite::new("format", "rustc", &["--version"]);
        r.execute(root, &folder, vec![build, examples, independent])
            .unwrap();
        assert!(!r.passed());
        assert_eq!(r.checks[0].outcome, Outcome::Fail);
        assert_eq!(r.checks[1].outcome, Outcome::Blocked);
        assert!(!folder.join("examples.log").exists());
        assert_eq!(r.checks[2].outcome, Outcome::Pass);
        assert!(!r.render(Format::Text).contains("rustc 1."));
        r.save(root).unwrap();
        let mut saved = Report::latest(root).unwrap();
        assert!(saved.render(Format::Markdown).contains("build.log"));
        saved.checks[0].outcome = Outcome::Pass;
        let rerun = saved
            .retry_plan(plan(&saved.profile, root, "1.5.0"))
            .unwrap();
        assert_eq!(
            rerun.iter().map(|s| s.id).collect::<Vec<_>>(),
            ["build", "examples"]
        );
        saved.retry = true;
        saved.checks[1].outcome = Outcome::Pass;
        saved.save(root).unwrap();
        assert!(
            Report::latest(root)
                .unwrap()
                .render(Format::Text)
                .contains("retry only")
        );
        assert!(saved.retry_plan(vec![]).is_err());
    }

    #[test]
    fn nonzero_exit_and_zero_selected_tests_are_failures() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let bad = Suite::new("invalid", "rustc", &["--bis-test-invalid-option"]);
        let failed = execute(root, root, bad).unwrap();
        assert_eq!(failed.outcome, Outcome::Fail);
        assert!(
            failed
                .diagnostic
                .unwrap()
                .contains("bis-test-invalid-option")
        );
        let mut empty = Suite::new("empty", "rustc", &["--version"]);
        empty.tests = true;
        let failed = execute(root, root, empty).unwrap();
        assert_eq!(failed.outcome, Outcome::Fail);
        assert_eq!(failed.passed_tests, Some(0));
    }

    #[test]
    fn bounded_diagnostics_and_multiple_rust_test_binaries() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("log");
        fs::write(
            &file,
            format!(
                "test result: ok. 2 passed; 0 failed;\ntest result: FAILED. 3 passed; 1 failed;\n{}end",
                "α".repeat(3000)
            ),
        )
        .unwrap();
        assert_eq!(test_count(&file).unwrap(), 5);
        let note = tail(&file).unwrap();
        assert_eq!(note.chars().count(), 400);
        assert!(note.ends_with("end"));
    }

    #[test]
    fn diagnostics_prefer_the_failure_to_trailing_usage() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("format.log");
        fs::write(
            &log,
            format!("Could not run rustfmt\nUsage: {}", "x".repeat(900)),
        )
        .unwrap();
        assert_eq!(tail(&log).unwrap(), "Could not run rustfmt");
    }

    #[test]
    fn missing_corrupt_and_unknown_reports_cannot_pass_or_launch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(Report::latest(root).is_err());
        fs::write(root.join("latest.json"), "bad data").unwrap();
        assert!(Report::latest(root).is_err());
        let mut report = stub();
        assert!(!report.passed());
        report.checks.push(Check {
            suite: "arbitrary-command".into(),
            outcome: Outcome::Fail,
            passed_tests: None,
            diagnostic: None,
            log: None,
        });
        assert!(
            report
                .retry_plan(plan(&report.profile, root, "1.5.0"))
                .is_err()
        );
    }
}
