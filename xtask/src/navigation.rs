//! Read current project documents on every request. Graph results are advisory only.
use crate::{
    plan,
    registry::{self, Impact, Registry},
};
use clap::{Args, Subcommand};
use std::{collections::BTreeSet, fs, path::Path, process::Command};

type Names = BTreeSet<String>;

#[derive(Args)]
pub struct Context {
    #[arg(long, group = "view")]
    feature: Option<String>,
    #[arg(long, group = "view")]
    affected: bool,
    #[arg(long, group = "view")]
    milestone: bool,
    #[arg(long, group = "view")]
    release: bool,
    #[arg(long, requires = "affected")]
    base: Option<String>,
    /// Approximate token limit, using four UTF-8 bytes per token.
    #[arg(long)]
    budget: Option<usize>,
}
#[derive(Args)]
pub struct Compare {
    #[arg(long, group = "scope")]
    feature: Option<String>,
    #[arg(long, group = "scope")]
    file: Option<String>,
    #[arg(long, group = "scope")]
    base: Option<String>,
    #[arg(long)]
    budget: Option<usize>,
}
#[derive(Subcommand)]
pub enum Graph {
    /// Check local index freshness without updating it.
    Status,
    /// Reindex tracked source files if needed.
    Refresh,
    /// Find symbols. Refresh on demand unless --no-refresh is set.
    Query {
        query: String,
        #[arg(long)]
        budget: Option<usize>,
        #[arg(long)]
        no_refresh: bool,
    },
}

fn limit(root: &Path, key: &str, budget: Option<usize>) -> Result<usize, String> {
    let value = budget.unwrap_or(registry::budget(root, key)?);
    if !(64..=8192).contains(&value) {
        return Err("budget must be 64..8192".into());
    }
    Ok(value)
}

fn bounded(mut text: String, budget: usize) -> String {
    let max = budget * 4;
    let suffix = "\n[truncated | raise --budget]";
    if text.len() > max {
        text.truncate(text.floor_char_boundary(max - suffix.len()));
        text.push_str(suffix);
    }
    text
}

fn graph(
    root: &Path,
    mode: &str,
    query: &str,
    budget: usize,
    no_refresh: bool,
) -> Result<String, String> {
    let mut cmd = Command::new(plan::python());
    cmd.current_dir(root)
        .args(["-B", "scripts/bis_graph.py", mode]);
    if !query.is_empty() {
        cmd.arg(query);
    }
    cmd.arg("--budget").arg(budget.to_string());
    if no_refresh {
        cmd.arg("--no-refresh");
    }
    let out = cmd
        .output()
        .map_err(|e| format!("graph helper unavailable: {e}"))?;
    let bytes = if out.status.success() {
        out.stdout
    } else {
        out.stderr
    };
    let text = bounded(String::from_utf8_lossy(&bytes).trim().to_owned(), budget);
    if out.status.success() {
        Ok(text)
    } else {
        Err(text)
    }
}

pub fn navigate(root: &Path, action: Graph) -> Result<String, String> {
    let (mode, query, budget, no_refresh) = match action {
        Graph::Status => ("status", String::new(), None, true),
        Graph::Refresh => ("refresh", String::new(), None, false),
        Graph::Query {
            query,
            budget,
            no_refresh,
        } => ("query", query, budget, no_refresh),
    };
    graph(
        root,
        mode,
        &query,
        limit(root, "graph", budget)?,
        no_refresh,
    )
}

fn list(names: &Names) -> String {
    if names.is_empty() {
        return "none".into();
    }
    names.iter().cloned().collect::<Vec<_>>().join(", ")
}

fn summary(root: &Path, version: &str, reg: &Registry, impact: &Impact) -> String {
    let checks = impact
        .select(root, version)
        .iter()
        .map(|s| s.id)
        .collect::<Vec<_>>()
        .join(", ");
    let selection = if impact.full.is_empty() {
        "focused"
    } else {
        "FULL REGRESSION"
    };
    let mut text = format!(
        "{selection} | {}\nDirect    {}\nDownstream {}\nChecks    {checks}\n",
        if impact.paths.is_empty() && !impact.direct.is_empty() {
            "feature scope".into()
        } else {
            format!("{} paths", impact.paths.len())
        },
        list(&impact.direct),
        list(&impact.indirect)
    );
    if !impact.full.is_empty() {
        text.push_str(&format!("Reason    {}\n", list(&impact.full)));
    }
    text.push_str(&format!("Review    {}\n", list(&impact.guides)));
    for id in &impact.guards {
        let rule = &reg.invariants[id];
        text.push_str(&format!("- {} [{}]\n", rule.rule, rule.source));
    }
    let inputs = impact
        .direct
        .iter()
        .flat_map(|id| reg.features[id].paths.iter())
        .filter(|s| s.starts_with("src/"))
        .cloned()
        .collect::<Vec<_>>();
    if !inputs.is_empty() {
        let hints = graph(root, "related", &inputs.join(","), 128, true)
            .unwrap_or_else(|_| "unavailable".into());
        text.push_str(&format!("Graph hints only | {hints}\n"));
    }
    if !impact.paths.is_empty() {
        text.push_str(&format!("Paths     {}\n", list(&impact.paths)));
    }
    text
}

pub fn impact(root: &Path, version: &str, args: Compare) -> Result<String, String> {
    let budget = limit(root, "impact", args.budget)?;
    let paths = if let Some(file) = args.file {
        Names::from([file.replace('\\', "/").trim_start_matches("./").to_owned()])
    } else if args.feature.is_some() {
        Names::new()
    } else {
        registry::changed(root, args.base.as_deref())?
    };
    let reg = Registry::load(root).map_err(|e| format!("full regression required: {e}"))?;
    let impact = reg.analyze(paths, args.feature.as_deref())?;
    Ok(bounded(summary(root, version, &reg, &impact), budget))
}

fn milestone(spec: &str, roadmap: &str) -> Result<(String, String), String> {
    let planned = spec
        .split_once("### Planned milestones")
        .ok_or("missing planned milestones")?
        .1;
    let row = planned
        .lines()
        .find(|line| line.starts_with("| v"))
        .ok_or("missing planned version")?;
    let next = row.split('|').nth(1).ok_or("missing milestone")?.trim();
    let marker = format!("## {next} ");
    let section = roadmap
        .split_once(&marker)
        .ok_or("missing roadmap section")?
        .1
        .split("\n## ")
        .next()
        .unwrap_or_default();
    if !roadmap.contains(&format!("next milestone is {next}.")) {
        return Err("roadmap and specification disagree".into());
    }
    Ok((next.into(), format!("{row}\n{section}")))
}

pub fn context(
    root: &Path,
    version: &str,
    head: &str,
    dirty: bool,
    args: Context,
) -> Result<String, String> {
    let key = if args.feature.is_some() {
        "feature"
    } else if args.affected {
        "impact"
    } else if args.milestone {
        "architecture"
    } else {
        "orientation"
    };
    let budget = limit(root, key, args.budget)?;
    let read = |name: &str| fs::read_to_string(root.join(name)).map_err(|e| format!("{name}: {e}"));
    let spec = read("PROJECT_SPEC.md")?;
    let roadmap = read("docs/roadmap.md")?;
    let (next, details) = milestone(&spec, &roadmap)?;
    let mut text = format!(
        "BIS {version} | {}{} | next product {next}\n",
        head.get(..12).unwrap_or(head),
        if dirty { " modified" } else { "" }
    );
    if args.milestone {
        text.push_str(&format!("PROJECT_SPEC.md and docs/roadmap.md\n{details}"));
        let strategy = read("ENGINEERING_STRATEGY.md")?;
        text.push_str(
            strategy
                .lines()
                .find(|s| s.starts_with(&format!("| {next} |")))
                .ok_or("missing verification guidance")?,
        );
    } else if args.release {
        let guide = read("docs/contributing.md")?;
        let steps = guide
            .split_once("## Release procedure")
            .ok_or("missing release procedure")?
            .1
            .split("### Distribution checks")
            .next()
            .unwrap_or_default();
        text.push_str(&format!("cargo xtask doctor --full\ncargo xtask verify release\nLocal verification only. Review docs/contributing.md including distribution checks.\n{steps}"));
    } else {
        let reg = Registry::load(root)?;
        if let Some(name) = args.feature {
            let impact = reg.analyze(Names::new(), Some(&name))?;
            let f = &reg.features[&name];
            text.push_str(&format!(
                "{} since {} | {}\nFiles     {}\nUpstream verification links    {}\n",
                f.name,
                f.since,
                f.guide,
                f.paths.join(", "),
                list(&f.depends.iter().cloned().collect())
            ));
            text.push_str(&summary(root, version, &reg, &impact));
        } else if args.affected {
            let impact = reg.analyze(registry::changed(root, args.base.as_deref())?, None)?;
            text.push_str(&summary(root, version, &reg, &impact));
        } else {
            let compatibility = read("docs/compatibility.md")?;
            for marker in ["schemas ", "SQLite format "] {
                if let Some((_, tail)) = compatibility.split_once(marker)
                    && let Some(number) = tail.split_whitespace().next()
                {
                    text.push_str(&format!("{marker}{} | ", number.trim_end_matches('.')));
                }
            }
            if let Some(line) = read("docs/projects.md")?
                .lines()
                .find(|line| line.starts_with("## Format "))
            {
                text.push_str(&format!("project format {} ", &line[10..]));
            }
            text.push_str("[docs/compatibility.md, docs/projects.md]\n");
            let features = reg.features.keys().cloned().collect();
            text.push_str(&format!(
                "Rust | engineering/features.json | {}\n",
                list(&features)
            ));
            for rule in reg.invariants.values() {
                text.push_str(&format!("- {} [{}]\n", rule.rule, rule.source));
            }
            text.push_str("Authority | PROJECT_SPEC.md, ENGINEERING_STRATEGY.md\nEngineering | docs/engineering.md\ncargo xtask context --feature NAME | impact | verify affected\nFull regression before merge. Release requires separate authorization.");
        }
    }
    Ok(bounded(text, budget))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_budget_and_stale_milestone() {
        let result = bounded("€".repeat(200), 64);
        assert!(result.len() <= 256 && result.contains("truncated"));
        assert!(
            milestone(
                "### Planned milestones\n| v1.6 | next |",
                "## v1.6 Title\nnext milestone is v1.7."
            )
            .is_err()
        );
    }
}
