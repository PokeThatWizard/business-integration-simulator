//! Format 1. Only a caller supplying local approvals can obtain an executable workspace.
#[path = "project_files.rs"]
mod files;
#[path = "replay.rs"]
mod replay;

use crate::{MAX_BYTES, TransformPolicy, Workspace, WorkspaceOptions, catalog::Policy, config};
use files::{Files, Manifest};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, io::Read, path::Path};

pub struct Project {
    files: Files,
    manifest: Manifest,
    document: String,
    required: BTreeSet<String>,
    transforms: TransformPolicy,
    plans: Vec<replay::Plan>,
    name: String,
    warnings: Vec<String>,
}

fn synthetic(value: &Value) -> Result<(), String> {
    match value {
        Value::Array(values) => {
            for v in values {
                synthetic(v)?;
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                if matches!(
                    k.to_ascii_lowercase().as_str(),
                    "authorization"
                        | "proxy-authorization"
                        | "cookie"
                        | "set-cookie"
                        | "password"
                        | "api_key"
                        | "x-api-key"
                        | "access_token"
                        | "refresh_token"
                        | "x-bis-key"
                        | "bis_amqp_password"
                        | "client_secret"
                        | "private_key"
                        | "key_sha256"
                ) {
                    return Err("remove credential fields from project resources".into());
                }
                synthetic(v)?;
            }
        }
        _ => (),
    }
    Ok(())
}

impl Project {
    fn build(mut files: Files, refresh: bool) -> Result<Self, String> {
        let manifest = files::check(&mut files, refresh)?;
        let mut value = config::parse(&files[&manifest.scenario])?;
        if let Some(path) = &manifest.openapi {
            let map = value.as_object_mut().ok_or("expected a scenario object")?;
            if map
                .insert("contract".into(), config::parse(&files[path])?)
                .is_some()
            {
                return Err("choose embedded or external OpenAPI".into());
            }
        }
        synthetic(&value)?;
        let mut required = BTreeSet::new();
        if let Some(map) = value["transforms"].as_object() {
            for id in map.values() {
                required.insert(id.as_str().ok_or("expected a transform ID")?.to_owned());
            }
        }
        // This registry is private to the snapshot. Compile to check compatibility only.
        let builtins: Vec<_> = required
            .iter()
            .filter(|s| !s.contains(':'))
            .cloned()
            .collect();
        let mut transforms = TransformPolicy::new(&builtins)?;
        for path in &manifest.scripts {
            if !required.contains(&transforms.register_script(&files[path])?) {
                return Err(format!("{path}: script pin does not match scenario"));
            }
        }
        let document = value.to_string();
        if config::parse(&document)? != value {
            return Err("scenario normalization changed values".into());
        }
        let scenario = config::load_approved(&document, None, false, &transforms)?;
        let seed = scenario
            .initial
            .as_ref()
            .ok_or("projects require a managed scenario")?;
        if seed.flow.as_ref().is_some_and(|f| {
            f.definition.clock != crate::workflow::Clock::Virtual
                || f.definition.events.values().any(|e| e.webhook.is_some())
        }) || scenario.routes.iter().any(|r| {
            r.rules.iter().any(|rule| rule.program.delay_ms() != 0)
                || r.fallback.as_ref().is_some_and(|v| v.delay_ms != 0)
        }) {
            return Err("projects require virtual time without delays or callbacks".into());
        }
        Policy::default().check(&scenario)?;
        let plans = replay::parse(&manifest, &files, seed)?;
        if json!({"project":files,"document":document})
            .to_string()
            .len()
            > MAX_BYTES
        {
            return Err("project exceeds designer transfer limit".into());
        }
        Ok(Self {
            files,
            manifest,
            document,
            required,
            transforms,
            plans,
            name: scenario.name,
            warnings: scenario.warnings,
        })
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        if path.is_dir() {
            return Self::build(files::directory(path, false)?, false);
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|f| f.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        Self::import(&bytes)
    }

    pub fn lock(root: &Path) -> Result<(), String> {
        let project = Self::build(files::directory(root, true)?, true)?;
        files::write(
            &root.join("bis.lock"),
            project.files["bis.lock"].as_bytes(),
            true,
        )
    }

    pub fn init(root: &Path) -> Result<(), String> {
        let resources = [
            ("bis.yaml", include_str!("../examples/portable/bis.yaml")),
            ("README.md", include_str!("../examples/portable/README.md")),
            (
                "scenarios/reporting.yaml",
                include_str!("../examples/reporting-fees.yaml"),
            ),
            (
                "contracts/reporting.yaml",
                include_str!("../examples/portable/reporting.yaml"),
            ),
            (
                "scripts/fees-v1.bis",
                include_str!("../examples/fees-v1.bis"),
            ),
            (
                "tests/reporting.yaml",
                include_str!("../examples/portable/steps.yaml"),
            ),
            (
                "fixtures/ordinary.json",
                include_str!("../examples/portable/ordinary.json"),
            ),
            (
                "fixtures/holiday.json",
                include_str!("../examples/portable/holiday.json"),
            ),
            (
                "fixtures/unsupported.json",
                include_str!("../examples/portable/unsupported.json"),
            ),
            (
                "verification/history.json",
                include_str!("../examples/portable/history.json"),
            ),
        ];
        let files = resources
            .into_iter()
            .map(|(k, s)| (k.to_owned(), s.replace("\r\n", "\n")))
            .collect();
        let project = Self::build(files, true)?;
        fs::create_dir(root).map_err(|e| e.to_string())?;
        for (name, text) in project.files {
            let path = root.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?
            }
            files::write(&path, text.as_bytes(), false)?;
        }
        Ok(())
    }

    pub fn inspect(&self) -> Value {
        json!({"name":self.name,"required_transforms":self.required,"warnings":self.warnings,
            "tests":self.manifest.tests,"lock":serde_json::from_str::<Value>(&self.files["bis.lock"]).expect("checked lock")})
    }

    pub fn package(&self, path: &Path) -> Result<(), String> {
        files::write(path, &files::archive(&self.files)?, false)
    }

    pub fn workspace(&self, approved: &[String], dashboard: bool) -> Result<Workspace, String> {
        if approved.len() != self.required.len()
            || approved
                .iter()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .ne(self.required.iter())
        {
            return Err("supply --allow-transform once per exact ID after reviewing bis inspect and the sources".into());
        }
        Workspace::open_with_transforms(
            &self.document,
            None,
            false,
            WorkspaceOptions {
                shared: None,
                database: None,
                database_limit_mib: 512,
                history_limit: 256,
                history_ttl_seconds: None,
                dashboard,
                catalog: false,
                catalog_webhooks: false,
            },
            self.transforms.clone(),
        )
    }

    pub(crate) fn import(bytes: &[u8]) -> Result<Self, String> {
        Self::build(files::unpack(bytes)?, false)
    }
}

// The catalog stores the checked resources and the exact editable projection.
// Old revisions remain plain scenario JSON.
const PREFIX: &str = "BISPROJ1\n";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    document: String,
    project: Option<Files>,
}

impl Project {
    pub(crate) fn catalog_document(self) -> String {
        format!(
            "{PREFIX}{}",
            json!({"document":self.document,"project":self.files})
        )
    }

    pub(crate) fn recover(text: &str) -> Result<Option<String>, String> {
        let Some(source) = text.strip_prefix(PREFIX) else {
            return Ok(None);
        };
        let draft: Draft = serde_json::from_str(source).map_err(|_| "invalid stored project")?;
        let project = Self::build(draft.project.ok_or("missing stored project")?, false)?;
        if draft.document != project.document {
            return Err("catalog project mismatch".into());
        }
        Ok(Some(project.document))
    }

    pub(crate) fn draft(text: &str) -> Result<Value, crate::actions::Failure> {
        match text.strip_prefix(PREFIX) {
            Some(data) => serde_json::from_str(data)
                .map_err(|_| crate::actions::Failure(500, "catalog_unavailable")),
            None => Ok(json!({"document":text})),
        }
    }

    pub(crate) fn design_import(bytes: &[u8], policy: &Policy) -> Result<Value, String> {
        let project = Self::import(bytes)?;
        policy.compile(&project.document)?;
        Ok(json!({"document":project.document,"project":project.files,"warnings":project.warnings}))
    }

    pub(crate) fn design_export(bytes: &[u8], policy: &Policy) -> Result<Vec<u8>, String> {
        let input: Draft = serde_json::from_slice(bytes).map_err(|_| "invalid project draft")?;
        let mut value = config::parse(&input.document)?;
        let files = if let Some(source) = input.project {
            let previous = Self::build(source, false)?;
            if value == config::parse(&previous.document)? {
                policy.compile(&previous.document)?;
                return files::archive(&previous.files);
            }
            let mut files = previous.files;
            if let Some(path) = previous.manifest.openapi {
                let contract = value
                    .as_object_mut()
                    .and_then(|v| v.remove("contract"))
                    .ok_or("missing project contract")?;
                if contract != config::parse(&files[&path])? {
                    files.insert(path, contract.to_string());
                }
            }
            files.insert(previous.manifest.scenario, value.to_string());
            files
        } else {
            Files::from([
                ("bis.yaml".into(),"format: 1\nscenario: scenarios/main.json\ninstructions: README.md\n".into()),
                ("README.md".into(),"Inspect with bis inspect FILE.bisproj. Review sources and required approvals before bis run FILE.bisproj. This draft has no replay plans.\n".into()),
                ("scenarios/main.json".into(),value.to_string()),
            ])
        };
        let project = Self::build(files, true)?;
        policy.compile(&project.document)?;
        files::archive(&project.files)
    }
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;
