//! Explicit ownership and downstream verification. Only compiled suite IDs can run.
use crate::plan::{self, Profile, Suite};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    process::Command,
};

type Names = BTreeSet<String>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    pub name: String,
    pub since: String,
    pub paths: Vec<String>,
    pub guide: String,
    pub depends: Vec<String>,
    pub suites: Vec<String>,
    pub invariants: Vec<String>,
    #[serde(default)]
    full: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invariant {
    pub name: String,
    pub rule: String,
    pub source: String,
}
pub struct Registry {
    pub features: BTreeMap<String, Feature>,
    pub invariants: BTreeMap<String, Invariant>,
    owners: BTreeMap<String, String>,
}

fn read<T: serde::de::DeserializeOwned>(root: &Path, name: &str) -> Result<T, String> {
    let bytes = fs::read(root.join(name)).map_err(|e| format!("{name}: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{name}: {e}"))
}

pub fn budget(root: &Path, key: &str) -> Result<usize, String> {
    let limits: BTreeMap<String, usize> = read(root, "engineering/context.json")?;
    for name in [
        "orientation",
        "feature",
        "graph",
        "impact",
        "success",
        "failure",
        "architecture",
    ] {
        if !matches!(limits.get(name), Some(64..=8192)) {
            return Err(format!("invalid or missing {name} budget"));
        }
    }
    limits
        .get(key)
        .copied()
        .ok_or_else(|| format!("unknown budget {key}"))
}

fn unique(items: &[String]) -> bool {
    items.iter().collect::<BTreeSet<_>>().len() == items.len()
}

impl Registry {
    pub fn load(root: &Path) -> Result<Self, String> {
        let features = read(root, "engineering/features.json")?;
        let invariants = read(root, "engineering/invariants.json")?;
        Self::validate(root, features, invariants)
    }

    fn validate(root: &Path, entries: Vec<Feature>, rules: Vec<Invariant>) -> Result<Self, String> {
        let mut features = BTreeMap::new();
        let mut invariants = BTreeMap::new();
        let mut owners = BTreeMap::new();
        let known = plan::plan(&Profile::Affected { base: None }, root, "0")
            .into_iter()
            .map(|s| s.id)
            .collect::<BTreeSet<_>>();
        let spec = fs::read_to_string(root.join("PROJECT_SPEC.md")).map_err(|e| e.to_string())?;
        let shipped = spec
            .split("### Planned milestones")
            .next()
            .unwrap_or_default();
        let versions: Names = shipped
            .lines()
            .filter_map(|line| {
                line.strip_prefix("| v")?
                    .split_once(" |")
                    .map(|(v, _)| format!("v{v}"))
            })
            .collect();
        let file = |s: &str| {
            Path::new(s)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
                && root.join(s).is_file()
        };
        for r in rules {
            if r.name.is_empty()
                || r.rule.is_empty()
                || !file(&r.source)
                || invariants.contains_key(&r.name)
            {
                return Err(format!("invalid invariant {}", r.name));
            }
            invariants.insert(r.name.clone(), r);
        }
        for f in entries {
            if f.name.is_empty()
                || features.contains_key(&f.name)
                || !versions.contains(&f.since)
                || !file(&f.guide)
                || f.paths.is_empty()
                || f.suites.is_empty()
                || f.invariants.is_empty()
                || !unique(&f.depends)
                || !unique(&f.suites)
                || !unique(&f.invariants)
                || f.invariants.iter().any(|id| !invariants.contains_key(id))
                || f.suites.iter().any(|id| !known.contains(id.as_str()))
            {
                return Err(format!(
                    "invalid feature, guide, suite or invariant for {}",
                    f.name
                ));
            }
            for path in &f.paths {
                if !file(path) || owners.insert(path.clone(), f.name.clone()).is_some() {
                    return Err(format!("missing or multiply owned path {path}"));
                }
            }
            features.insert(f.name.clone(), f);
        }
        for version in versions {
            if !features.values().any(|f| f.since == version) {
                return Err(format!("unregistered milestone {version}"));
            }
        }
        let mut resolved = Names::new();
        while resolved.len() < features.len() {
            let before = resolved.len();
            for f in features.values() {
                if f.depends.iter().all(|d| resolved.contains(d)) {
                    resolved.insert(f.name.clone());
                }
            }
            if before == resolved.len() {
                return Err("unknown or cyclic feature dependencies".into());
            }
        }
        for entry in fs::read_dir(root.join("src")).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            let name = format!("src/{}", path.file_name().unwrap().to_string_lossy());
            if !owners.contains_key(&name) {
                return Err(format!("unregistered source {name}"));
            }
        }
        Ok(Self {
            features,
            invariants,
            owners,
        })
    }

    pub fn analyze(&self, paths: Names, feature: Option<&str>) -> Result<Impact, String> {
        let mut result = Impact::default();
        if let Some(name) = feature {
            if !self.features.contains_key(name) {
                return Err(format!("unknown feature {name}"));
            }
            result.direct.insert(name.into());
        }
        for path in &paths {
            if let Some(owner) = self.owners.get(path) {
                result.direct.insert(owner.clone());
            } else if path.ends_with(".md")
                && (path.starts_with("docs/")
                    || !path.contains('/')
                    || path.starts_with(".agents/"))
            {
                result.suites.insert("documentation".into());
                if path == "README.md" {
                    result.suites.insert("examples".into());
                }
                result.guides.insert(path.clone());
            } else {
                result
                    .full
                    .insert(format!("unmapped or cross-cutting change {path}"));
            }
        }
        for name in &result.direct {
            if self.features[name].full {
                result.full.insert(format!("shared boundary {name}"));
            }
        }
        let mut all = result.direct.clone();
        loop {
            let before = all.len();
            for f in self.features.values() {
                if f.depends.iter().any(|d| all.contains(d)) {
                    all.insert(f.name.clone());
                }
            }
            if before == all.len() {
                break;
            }
        }
        for name in &all {
            let f = &self.features[name];
            result.guides.insert(f.guide.clone());
            result.suites.extend(f.suites.iter().cloned());
            result.guards.extend(f.invariants.iter().cloned());
        }
        result.indirect = all.difference(&result.direct).cloned().collect();
        if paths.is_empty() && feature.is_none() {
            result.suites.extend(["format".into(), "check".into()]);
        } else if !all.is_empty() {
            result.suites.extend(["format".into(), "lint".into()]);
        }
        result.paths = paths;
        Ok(result)
    }
}

#[derive(Default)]
pub struct Impact {
    pub paths: Names,
    pub direct: Names,
    pub indirect: Names,
    pub full: Names,
    pub guards: Names,
    pub guides: Names,
    suites: Names,
}

impl Impact {
    pub fn select(&self, root: &Path, version: &str) -> Vec<Suite> {
        if !self.full.is_empty() {
            return plan::plan(&Profile::Regression, root, version);
        }
        let mut candidates = plan::plan(&Profile::Affected { base: None }, root, version);
        let mut wanted = self.suites.clone();
        // One invocation of the complete HTTP test target covers all its filtered subsets.
        if wanted.contains("http") {
            for suite in &candidates {
                if suite.tests
                    && suite.args.len() == 5
                    && suite.args[..4] == ["test", "--locked", "--test", "http"]
                {
                    wanted.remove(suite.id);
                }
            }
        }
        for suite in candidates.iter().rev() {
            if wanted.contains(suite.id)
                && let Some(dep) = suite.requires
            {
                wanted.insert(dep.into());
            }
        }
        candidates.retain(|s| wanted.contains(s.id));
        if candidates.is_empty() || candidates.len() != wanted.len() {
            return plan::plan(&Profile::Regression, root, version);
        }
        candidates
    }
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "git {} failed, check comparison base and repository",
            args[0]
        ));
    }
    String::from_utf8(out.stdout).map_err(|_| "non-UTF-8 Git path".into())
}

pub fn changed(root: &Path, base: Option<&str>) -> Result<Names, String> {
    let mut paths = Names::new();
    let mut collect = |args: &[&str]| -> Result<(), String> {
        paths.extend(git(root, args)?.split_terminator('\0').map(str::to_owned));
        Ok(())
    };
    if let Some(base) = base {
        if base.starts_with('-') || base.is_empty() {
            return Err("invalid base".into());
        }
        let common = git(root, &["merge-base", "HEAD", base])?;
        collect(&[
            "diff",
            "--no-renames",
            "--name-only",
            "-z",
            common.trim(),
            "HEAD",
            "--",
        ])?;
    }
    collect(&[
        "diff",
        "--no-renames",
        "--name-only",
        "-z",
        "--cached",
        "--",
    ])?;
    collect(&["diff", "--no-renames", "--name-only", "-z", "--"])?;
    collect(&["ls-files", "--others", "--exclude-standard", "-z"])?;
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
    }
    fn ids(suites: Vec<Suite>) -> Vec<&'static str> {
        suites.into_iter().map(|s| s.id).collect()
    }

    #[test]
    fn current_ownership_and_downstream_coverage() {
        budget(root(), "impact").unwrap();
        let reg = Registry::load(root()).unwrap();
        let changed = reg
            .analyze(Names::from(["src/script.rs".into()]), None)
            .unwrap();
        assert_eq!(changed.direct, Names::from(["scripting".into()]));
        let plan = ids(changed.select(root(), "1"));
        for id in [
            "scripting",
            "transformations",
            "projects",
            "http",
            "amqp-probe",
            "amqp-clients",
            "build",
            "package-browser",
        ] {
            assert!(plan.contains(&id), "{id}");
        }
        assert!(changed.guards.contains("approval"));
        assert!(!plan.contains(&"designer")); // already covered by the complete HTTP target
        assert!(plan.contains(&"package-browser"));
        assert_eq!(
            plan,
            ids(reg
                .analyze(Names::new(), Some("scripting"))
                .unwrap()
                .select(root(), "1"))
        );
        assert!(reg.analyze(Names::new(), Some("typo")).is_err());
    }

    #[test]
    fn registration_owner_includes_its_script_callers() {
        let reg = Registry::load(root()).unwrap();
        let change = reg
            .analyze(Names::from(["src/transforms.rs".into()]), None)
            .unwrap();
        assert!(change.suites.contains("workspace"));
        let checks = ids(change.select(root(), "1"));
        for id in [
            "scripting",
            "transformations",
            "http", // includes the workspace tests
            "projects",
            "amqp-lifecycle",
        ] {
            assert!(checks.contains(&id), "missing {id}");
        }
    }

    #[test]
    fn docs_and_unknown_or_critical_changes() {
        let reg = Registry::load(root()).unwrap();
        let select = |s: &str| {
            ids(reg
                .analyze(Names::from([s.into()]), None)
                .unwrap()
                .select(root(), "1"))
        };
        assert_eq!(select("docs/projects.md"), ["documentation"]);
        assert_eq!(select("README.md"), ["documentation", "build", "examples"]);
        assert_eq!(
            ids(reg.analyze(Names::new(), None).unwrap().select(root(), "1")),
            ["format", "check"]
        );
        for name in [
            "src/engine.rs",
            "src/storage.rs",
            "src/future.rs",
            "Cargo.lock",
            "some/file",
            "engineering/features.json",
        ] {
            assert_eq!(
                select(name),
                ids(plan::plan(&Profile::Regression, root(), "1"))
            );
        }
        assert!(select("src/project.rs").contains(&"workspace"));
        let designer = select("src/designer.js");
        assert!(
            designer.contains(&"designer")
                && designer.contains(&"dashboard")
                && designer.contains(&"package-browser")
        );
    }

    #[test]
    fn broken_registries_cannot_reduce_checks() {
        for problem in 0..7 {
            let mut features: Vec<Feature> = read(root(), "engineering/features.json").unwrap();
            let rules = read(root(), "engineering/invariants.json").unwrap();
            let f = features.iter_mut().find(|f| f.name == "scripting").unwrap();
            match problem {
                0 => f.depends.push("unknown".into()),
                1 => f.depends.push("transformations".into()),
                2 => f.suites = vec!["not-a-suite".into()],
                3 => f.paths.push("src/engine.rs".into()),
                4 => f.guide = "missing.md".into(),
                5 => f.invariants = vec!["unknown".into()],
                _ => f.paths = vec!["tests/support/scripts.rs".into()],
            }
            assert!(Registry::validate(root(), features, rules).is_err());
        }
    }

    #[test]
    fn staged_unstaged_renamed_untracked_and_branch_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = |args: &[&str]| git(root, args).unwrap();
        run(&["init", "-q"]);
        for file in ["start", "staged", "edit", "removed"] {
            fs::write(root.join(file), "old").unwrap();
        }
        run(&["add", "."]);
        let commit = || {
            run(&[
                "-c",
                "user.name=BIS",
                "-c",
                "user.email=bis@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=",
                "commit",
                "-qm",
                "fixture",
            ])
        };
        commit();
        let base = run(&["rev-parse", "HEAD"]);
        run(&["mv", "start", "new path"]);
        commit();
        assert!(changed(root, None).unwrap().is_empty());
        fs::write(root.join("staged"), "next").unwrap();
        run(&["add", "staged"]);
        fs::write(root.join("staged"), "old").unwrap();
        fs::write(root.join("edit"), "new").unwrap();
        fs::write(root.join("untracked file"), "added").unwrap();
        fs::remove_file(root.join("removed")).unwrap();
        assert_eq!(
            changed(root, Some(base.trim())).unwrap(),
            [
                "start",
                "new path",
                "edit",
                "staged",
                "removed",
                "untracked file"
            ]
            .into_iter()
            .map(str::to_owned)
            .collect()
        );
        assert!(changed(root, Some("--help")).is_err());
        assert!(changed(root, Some("missing-ref")).is_err());
    }
}
