//! Compare only redacted observations. Internal jobs occupy sequence numbers too.
use super::{Failure, Interaction};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::VecDeque;

const INVALID: Failure = Failure(400, "invalid_assertions");
const MAX_CALLS: usize = 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    #[serde(default)]
    after_sequence: u64,
    expectations: Vec<Expectation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expectation {
    #[serde(default, deserialize_with = "crate::config::present")]
    expr: Option<Value>,
    method: String,
    #[serde(default, deserialize_with = "crate::config::present")]
    route: Option<String>,
    #[serde(default, deserialize_with = "crate::config::present")]
    rule: Option<String>,
    #[serde(default, deserialize_with = "crate::config::present")]
    outcome: Option<String>,
    #[serde(default, deserialize_with = "crate::config::present")]
    status: Option<u16>,
    #[serde(default, deserialize_with = "crate::config::present")]
    generation: Option<u64>,
    #[serde(default = "one")]
    count: usize,
}

fn one() -> usize {
    1
}

impl Expectation {
    fn difference(&self, entry: &Interaction) -> Option<&'static str> {
        if self.method != entry.method {
            return Some("method");
        }
        if self
            .route
            .as_ref()
            .is_some_and(|s| Some(s) != entry.route.as_ref())
        {
            return Some("route");
        }
        if self
            .rule
            .as_ref()
            .is_some_and(|s| Some(s) != entry.rule.as_ref())
        {
            return Some("rule");
        }
        if self.status.is_some_and(|n| n != entry.status) {
            return Some("status");
        }
        if self.outcome.as_ref().is_some_and(|s| s != &entry.outcome) {
            return Some("outcome");
        }
        if self.generation.is_some_and(|n| n != entry.generation) {
            return Some("generation");
        }
        None
    }
}

impl Plan {
    pub fn parse(body: &[u8]) -> Result<Self, Failure> {
        let shape: Value = serde_json::from_slice(body).map_err(|_| INVALID)?;
        let rows = shape["expectations"].as_array().ok_or(INVALID)?;
        if rows.len() > 128 || !rows.iter().all(Value::is_object) {
            return Err(INVALID);
        }
        let plan: Self = serde_json::from_slice(body).map_err(|_| INVALID)?;
        let mut remaining = MAX_CALLS;
        for row in &plan.expectations {
            if let Some(expr) = &row.expr {
                crate::expression::validate(expr, crate::expression::Scope::Evidence, None)
                    .map_err(|_| INVALID)?;
            }
            if row.count == 0
                || row.method.len() > 32
                || axum::http::Method::from_bytes(row.method.as_bytes()).is_err()
                || row.status.is_some_and(|n| !(100..=599).contains(&n))
                || row
                    .route
                    .as_ref()
                    .is_some_and(|s| crate::config::parameters(s, true).is_err())
                || row
                    .rule
                    .as_ref()
                    .is_some_and(|s| crate::config::check_name(s).is_err())
                || row
                    .outcome
                    .as_ref()
                    .is_some_and(|s| crate::config::check_name(s).is_err())
            {
                return Err(INVALID);
            }
            remaining = remaining.checked_sub(row.count).ok_or(INVALID)?;
        }
        Ok(plan)
    }

    pub fn check(&self, history: &VecDeque<Interaction>, through: u64) -> Result<Value, Failure> {
        let mut entries = history.iter().filter(|e| e.sequence > self.after_sequence);
        // Sequence numbers are unique, strictly ordered and never reused.
        if through.checked_sub(self.after_sequence) != Some(entries.clone().count() as u64) {
            return Err(Failure(409, "history_incomplete"));
        }
        let mut requests = entries.by_ref().filter(|e| {
            !(e.rule.is_some()
                && e.route.is_none()
                && matches!(e.method.as_str(), "EVENT" | "WEBHOOK" | "AMQP"))
        });
        let mut budget = crate::expression::Budget::default();
        let mut matched = 0;
        for (index, expected) in self.expectations.iter().enumerate() {
            for occurrence in 1..=expected.count {
                let actual = requests.next();
                let difference = match actual {
                    Some(entry) => expected.difference(entry),
                    None => Some("missing_request"),
                };
                if let Some(reason) = difference {
                    return Ok(
                        json!({"passed":false,"through_sequence":through,"matched":matched,"expectation":index+1,"occurrence":occurrence,"reason":reason,"actual":actual}),
                    );
                }
                if let (Some(expr), Some(entry)) = (&expected.expr, actual) {
                    let entry = serde_json::to_value(entry).map_err(|_| INVALID)?;
                    let input = crate::expression::Inputs {
                        entry: Some(&entry),
                        ..Default::default()
                    };
                    let pass = crate::expression::predicate(expr, &input, None, &mut budget)
                        .map_err(|e| {
                            if e.1 == "expression_missing" {
                                Failure(409, "insufficient_evidence")
                            } else {
                                e
                            }
                        })?;
                    if !pass {
                        return Ok(
                            json!({"passed":false,"through_sequence":through,"matched":matched,"expectation":index+1,"occurrence":occurrence,"reason":"expr","actual":actual}),
                        );
                    }
                }
                matched += 1;
            }
        }
        if let Some(extra) = requests.next() {
            return Ok(
                json!({"passed":false,"through_sequence":through,"matched":matched,"reason":"unexpected_request","actual":extra}),
            );
        }
        Ok(json!({"passed":true,"through_sequence":through,"matched":matched}))
    }
}
