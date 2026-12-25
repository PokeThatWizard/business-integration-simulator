//! Validate all plans before running the first one. No arbitrary admin paths.
use super::{Files, Manifest, Project, synthetic};
use crate::{Workspace, actions::Records, config, instances::verification, messaging};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Request {
        method: String,
        path: String,
        fixture: Option<String>,
        status: u16,
        #[serde(default, deserialize_with = "config::present")]
        json: Option<Value>,
    },
    AdvanceMs(u64),
    Verify(String),
    Messages(Value),
}

pub(super) fn parse(
    manifest: &Manifest,
    files: &Files,
    seed: &Records,
) -> Result<Vec<Plan>, String> {
    for path in &manifest.fixtures {
        synthetic(
            &serde_json::from_str(&files[path])
                .map_err(|_| format!("{path}: invalid JSON fixture"))?,
        )?;
    }
    for path in &manifest.verification {
        synthetic(
            &serde_json::from_str(&files[path])
                .map_err(|_| format!("{path}: invalid verification JSON"))?,
        )?;
        verification::Plan::parse(files[path].as_bytes())
            .map_err(|e| format!("{path}: {}", e.1))?;
    }
    let mut remaining = 128;
    let mut plans = Vec::new();
    for path in &manifest.tests {
        let value = config::parse(&files[path])?;
        synthetic(&value)?;
        let plan: Plan = serde_json::from_value(value).map_err(|e| format!("{path}: {e}"))?;
        if plan.steps.is_empty() || plan.steps.len() > remaining {
            return Err("empty plan or more than 128 steps".into());
        }
        remaining -= plan.steps.len();
        let mut clock = 0u64;
        for (index, step) in plan.steps.iter().enumerate() {
            let valid = match step {
                Step::Request {
                    method,
                    path,
                    fixture,
                    status,
                    ..
                } => {
                    matches!(method.as_str(), "GET" | "POST" | "PUT" | "DELETE" | "PATCH")
                        && config::valid_path(path)
                        && (200..=599).contains(status)
                        && fixture
                            .as_ref()
                            .is_none_or(|f| manifest.fixtures.contains(f))
                }
                Step::Verify(name) => manifest.verification.contains(name),
                Step::AdvanceMs(delta) => {
                    clock = clock.checked_add(*delta).ok_or("virtual clock overflow")?;
                    seed.flow.is_some()
                }
                Step::Messages(value) => {
                    let expectation: messaging::Expectation = serde_json::from_value(value.clone())
                        .map_err(|_| "invalid message expectation")?;
                    seed.broker
                        .as_ref()
                        .is_some_and(|b| expectation.check(&b.view(0, 0)).is_ok())
                }
            };
            if !valid {
                return Err(format!(
                    "{path} step {}: invalid step or dependency",
                    index + 1
                ));
            }
        }
        plans.push(plan);
    }
    Ok(plans)
}

async fn admin(workspace: &Workspace, action: &str, body: &str) -> Result<Value, String> {
    let path = format!("/admin/v1/instances/1/{action}");
    let (status, result) = workspace.replay("POST", &path, body).await?;
    if status != 200 {
        return Err(format!("{action} returned {status}"));
    }
    if action != "controls" && result.as_ref().is_none_or(|r| r["passed"] != true) {
        return Err(format!("{action} failed"));
    }
    Ok(json!({"action":action,"status":status}))
}

impl Step {
    async fn execute(&self, workspace: &Workspace, files: &Files) -> Result<Value, String> {
        match self {
            Self::Request {
                method,
                path,
                fixture,
                status,
                json,
            } => {
                let body = fixture.as_ref().map_or("", |p| files[p].as_str());
                let (actual, response) = workspace
                    .replay(method, &format!("/instances/1{path}"), body)
                    .await?;
                if actual != *status {
                    return Err(format!("expected {status}, got {actual}"));
                }
                if &response != json {
                    return Err("response JSON mismatch".into());
                }
                let digest = response.map(|v| crate::access::fingerprint(v.to_string().as_bytes()));
                Ok(json!({"action":"request","status":actual,"json_sha256":digest}))
            }
            Self::AdvanceMs(delta) => {
                admin(
                    workspace,
                    "controls",
                    &json!({"advance_ms":delta}).to_string(),
                )
                .await
            }
            Self::Verify(path) => admin(workspace, "verify", &files[path]).await,
            Self::Messages(data) => admin(workspace, "verify-messages", &data.to_string()).await,
        }
    }
}

impl Project {
    pub async fn test(&self, approved: &[String]) -> Result<Value, String> {
        if self.plans.is_empty() {
            return Err("no project tests declared".into());
        }
        let mut results = Vec::new();
        for (path, plan) in self.manifest.tests.iter().zip(&self.plans) {
            let workspace = self.workspace(approved, false)?;
            if workspace
                .replay("POST", "/admin/v1/instances", "{}")
                .await?
                .0
                != 201
            {
                return Err("cannot create test instance".into());
            }
            let mut steps = Vec::new();
            for (i, step) in plan.steps.iter().enumerate() {
                steps.push(
                    step.execute(&workspace, &self.files)
                        .await
                        .map_err(|e| format!("{path} step {}: {e}", i + 1))?,
                );
            }
            results.push(json!({"plan":path,"steps":steps}));
        }
        Ok(json!({"passed":true,"results":results}))
    }
}
