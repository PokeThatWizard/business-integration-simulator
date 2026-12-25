use crate::actions::{Action, Initial, Program, Records};
use crate::engine::{Conditions, Fields, Reply, Route, Rule, Scenario};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::BTreeSet;

pub const MAX_BYTES: usize = 1024 * 1024;

const MAX_ITEMS: usize = 128;

pub(crate) fn parse(text: &str) -> Result<Value, String> {
    if text.len() > MAX_BYTES {
        return Err("configuration exceeds 1 MiB".into());
    }
    let mut budget = serde_saphyr::Budget::default();
    budget.max_depth = 64;
    budget.max_documents = 1;
    budget.max_aliases = 0;
    budget.max_anchors = 0;
    let mut options = serde_saphyr::Options::default();
    options.budget = Some(budget);
    options.merge_keys = serde_saphyr::MergeKeyPolicy::Error;
    options.reject_unsupported_tags = true;
    options.strict_booleans = true;
    options.with_snippet = false;
    serde_saphyr::from_str_with_options(text, options).map_err(|error| error.to_string())
}

// Missing fields use Default::default(). A present null must still be deserialized.
pub(crate) fn present<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    schema_version: u32,
    name: String,
    routes: Vec<RouteDef>,
    #[serde(default, deserialize_with = "present")]
    initial_data: Option<Initial>,
    #[serde(default, deserialize_with = "present")]
    transforms: Option<std::collections::BTreeMap<String, String>>,
    #[serde(default, deserialize_with = "present")]
    workflow: Option<crate::workflow::Definition>,
    #[serde(default, deserialize_with = "present")]
    messaging: Option<crate::messaging::Config>,
    #[serde(default, deserialize_with = "present")]
    contract: Option<Value>,
    #[serde(default)]
    validate_responses: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RouteDef {
    method: String,
    path: String,
    rules: Vec<RuleDef>,
    #[serde(default, deserialize_with = "present")]
    fallback: Option<ResponseDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleDef {
    name: String,
    #[serde(default)]
    priority: i32,
    #[serde(default, deserialize_with = "present")]
    when: Option<When>,
    actions: Vec<Action>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct When {
    #[serde(default, deserialize_with = "present")]
    expr: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    path: Option<Fields>,
    #[serde(default, deserialize_with = "present")]
    record: Option<crate::workflow::RecordMatch>,
    #[serde(default, deserialize_with = "present")]
    request_number: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    headers: Option<Fields>,
    #[serde(default, deserialize_with = "present")]
    query: Option<Fields>,
    #[serde(default, deserialize_with = "present")]
    json: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResponseDef {
    pub status: u16,
    #[serde(default)]
    pub delay_ms: u32,
    #[serde(default, deserialize_with = "present")]
    pub fault: Option<crate::engine::Fault>,
    #[serde(default, deserialize_with = "present")]
    pub json: Option<Value>,
}

pub(crate) fn check_name(name: &str) -> Result<(), String> {
    if !(1..=64).contains(&name.len())
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err("name must contain 1–64 ASCII letters, digits, hyphens or underscores".into());
    }
    Ok(())
}

pub(crate) fn valid_path(path: &str) -> bool {
    path == "/"
        || path.strip_prefix('/').is_some_and(|p| {
            p.split('/').all(|segment| {
                !matches!(segment, "" | "." | "..")
                    && segment
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
            })
        })
}

pub(crate) fn parameters(path: &str, managed: bool) -> Result<Vec<&str>, String> {
    let error = || format!("invalid route path {path:?}");
    if managed && path.len() > 512 {
        return Err(error());
    }
    if valid_path(path) {
        return Ok(vec![]);
    }
    if !managed {
        return Err(error());
    }
    let mut names = Vec::new();
    for part in path.strip_prefix('/').ok_or_else(error)?.split('/') {
        if let Some(name) = crate::engine::parameter(part) {
            crate::schema::identifier(name).map_err(|_| error())?;
            if names.len() >= 8 || names.contains(&name) {
                return Err(error());
            }
            names.push(name);
        } else if part.is_empty() || !valid_path(&format!("/{part}")) {
            return Err(error());
        }
    }
    Ok(names)
}

impl When {
    fn validate(self, seed: Option<&Records>, capture: &[&str]) -> Result<Conditions, String> {
        if self.path.as_ref().is_some_and(|p| {
            p.is_empty()
                || p.iter()
                    .any(|(k, v)| !capture.contains(&k.as_str()) || !crate::actions::valid_key(v))
        }) {
            return Err("invalid when.path name or value".into());
        }
        if let Some(v) = &self.expr {
            let data = seed
                .filter(|s| s.expressions)
                .ok_or("when.expr requires schema 5")?;
            crate::expression::validate(
                v,
                crate::expression::Scope::Http(capture, None),
                Some(data),
            )?;
        }
        if self.request_number.is_some() || self.record.is_some() {
            let seed = seed
                .filter(|s| s.flow.is_some())
                .ok_or("state and count conditions require schema 3")?;
            if self.request_number == Some(0) {
                return Err("request_number must be positive".into());
            }
            if let Some(record) = &self.record {
                record.validate(seed, capture)?;
            }
        } else if self.expr.is_none()
            && self.path.is_none()
            && self.headers.is_none()
            && self.query.is_none()
            && self.json.is_none()
        {
            return Err("when requires path, headers, query or json".into());
        }
        let mut headers = Fields::new();
        if let Some(fields) = self.headers {
            if fields.is_empty() {
                return Err("headers cannot be empty".into());
            }
            for (key, value) in fields {
                let name = axum::http::HeaderName::try_from(key.as_str())
                    .map_err(|_| format!("invalid header name {key:?}"))?;
                if value.is_empty()
                    || value.trim() != value
                    || !value.bytes().all(|b| (32..=126).contains(&b))
                {
                    return Err(format!("invalid header value for {key}"));
                }
                if headers.insert(name.to_string(), value).is_some() {
                    return Err(format!("duplicate header {key}"));
                }
            }
        }
        if self
            .query
            .as_ref()
            .is_some_and(|q| q.is_empty() || q.contains_key(""))
        {
            return Err("query requires at least one entry and nonempty names".into());
        }
        Ok(Conditions {
            expr: self.expr,
            path: self.path.unwrap_or_default(),
            record: self.record,
            request_number: self.request_number,
            headers,
            query: self.query.unwrap_or_default(),
            json: self.json,
        })
    }
}

impl ResponseDef {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !(200..=599).contains(&self.status) {
            return Err(format!(
                "status must be 200 through 599, got {}",
                self.status
            ));
        }
        if self.delay_ms > 30_000 {
            return Err("delay_ms exceeds 30000".into());
        }
        if self.fault.is_some() && self.json.is_some() {
            return Err("fault and json are mutually exclusive".into());
        }
        if (self.json.is_some() || self.fault.is_some()) && matches!(self.status, 204 | 205 | 304) {
            return Err(format!("status {} forbids a body", self.status));
        }
        Ok(())
    }

    pub(crate) fn prepare(self) -> Result<Reply, String> {
        self.validate()?;
        let json = self
            .json
            .map(|v| serde_json::to_vec(&v))
            .transpose()
            .map_err(|e| e.to_string())?;
        Ok(Reply {
            status: self.status,
            delay_ms: self.delay_ms,
            fault: self.fault,
            json,
        })
    }
}

impl RuleDef {
    fn validate(self, initial: Option<&Records>, capture: &[&str]) -> Result<Rule, String> {
        check_name(&self.name)?;
        let program = Program::compile(self.actions, initial, capture)?;
        let conditions = self
            .when
            .map(|when| when.validate(initial, capture))
            .transpose()?
            .unwrap_or_default();
        Ok(Rule {
            name: self.name,
            priority: self.priority,
            conditions,
            program,
        })
    }
}

impl RouteDef {
    fn validate(
        self,
        index: usize,
        warnings: &mut Vec<String>,
        initial: Option<&Records>,
    ) -> Result<Route, String> {
        if !matches!(
            self.method.as_str(),
            "GET" | "POST" | "PUT" | "PATCH" | "DELETE"
        ) {
            return Err(format!("unsupported method {:?}", self.method));
        }
        let capture = parameters(&self.path, initial.is_some())?;
        if !(1..=MAX_ITEMS).contains(&self.rules.len()) {
            return Err(format!("rules requires 1–{MAX_ITEMS} entries"));
        }
        let mut names = BTreeSet::new();
        let mut rules = Vec::new();
        for (i, def) in self.rules.into_iter().enumerate() {
            if !names.insert(def.name.clone()) {
                return Err(format!("rules[{i}] duplicate rule name {:?}", def.name));
            }
            let rule = def
                .validate(initial, &capture)
                .map_err(|e| format!("rules[{i}].{e}"))?;
            rules.push(rule);
        }
        let fallback = self
            .fallback
            .map(ResponseDef::prepare)
            .transpose()
            .map_err(|e| format!("fallback.{e}"))?;
        let mut route = Route {
            index,
            method: self.method,
            path: self.path,
            rules,
            fallback,
        };
        diagnose(&route, warnings);
        // Stable sort preserves declaration order on ties, including i32::MIN.
        route.rules.sort_by_key(|r| std::cmp::Reverse(r.priority));
        Ok(route)
    }
}

fn diagnose(route: &Route, warnings: &mut Vec<String>) {
    let label = format!("{} {}", route.method, route.path);
    for (index, rule) in route.rules.iter().enumerate() {
        let earlier = route.rules.iter().enumerate().filter(|(i, r)| {
            r.priority > rule.priority || (r.priority == rule.priority && *i < index)
        });
        let winner = earlier
            .filter(|(_, r)| {
                r.conditions.matches(&rule.conditions)
                    || (r.priority == rule.priority && r.conditions.overlaps(&rule.conditions))
            })
            .min_by_key(|(i, r)| (std::cmp::Reverse(r.priority), *i));
        if let Some((_, other)) = winner {
            let reason = if other.conditions.matches(&rule.conditions) {
                "shadows"
            } else {
                "wins on overlap with"
            };
            warnings.push(format!("{label}: {} {reason} {}", other.name, rule.name));
        }
    }
    if route.fallback.is_some()
        && route
            .rules
            .iter()
            .any(|r| r.conditions == Conditions::default())
    {
        warnings.push(format!("{label}: fallback is unreachable"));
    }
}

// Serde also accepts positional arrays for structs. Only the three ordered lists
// and arbitrary JSON payloads may contain arrays in a scenario.
fn check_shape(value: &Value, path: &str, workflows: bool) -> Result<(), String> {
    let Some(fields) = value.as_object() else {
        return Err(format!("{path} must be a mapping"));
    };
    for (field, child) in fields {
        match field.as_str() {
            "routes" | "rules" | "actions" => {
                let items = child
                    .as_array()
                    .ok_or_else(|| format!("{path}.{field} must be a list"))?;
                for (i, item) in items.iter().enumerate() {
                    check_shape(item, &format!("{path}.{field}[{i}]"), workflows)?;
                }
            }
            "schedule" | "list" if !workflows => {
                return Err(format!(
                    "{path}: unknown variant {field} (requires schema 3)"
                ));
            }
            "workflow" => {
                let Some(workflow) = child.as_object() else {
                    return Err("workflow must be a mapping".into());
                };
                if let Some(events) = workflow.get("events").and_then(Value::as_object) {
                    for (name, event) in events {
                        if !event.is_object() {
                            return Err(format!("workflow.events.{name} must be a mapping"));
                        }
                    }
                }
            }
            "schedule" | "list" | "record" | "respond" | "when" | "fallback" | "store"
            | "generate_id" | "retrieve" => {
                check_shape(child, &format!("{path}.{field}"), workflows)?
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn load(text: &str) -> Result<Scenario, String> {
    load_with_contract(text, None, false)
}

/// An explicitly supplied contract replaces the embedded snapshot for this run only.
pub fn load_with_contract(
    text: &str,
    external: Option<&str>,
    strict: bool,
) -> Result<Scenario, String> {
    load_approved(text, external, strict, &crate::TransformPolicy::default())
}

pub(crate) fn load_approved(
    text: &str,
    external: Option<&str>,
    strict: bool,
    transforms: &crate::TransformPolicy,
) -> Result<Scenario, String> {
    // Resolve YAML scalar types before typed deserialization to avoid string/number coercion.
    let value = parse(text)?;
    check_shape(
        &value,
        "scenario",
        matches!(value["schema_version"].as_u64(), Some(3..=5)),
    )?;
    let file: File = serde_path_to_error::deserialize(value).map_err(|e| e.to_string())?;
    if file.schema_version != 5 && file.transforms.is_some() {
        return Err("transforms require schema 5".into());
    }
    if file.schema_version != 5 && (file.schema_version == 4) != file.messaging.is_some() {
        return Err("messaging requires schema 4 or 5 and is mandatory in schema 4".into());
    }
    if file.schema_version < 3 && file.workflow.is_some() {
        return Err("workflow requires schema 3".into());
    }
    let initial = match (file.schema_version, file.initial_data) {
        (1, None) => None,
        (1, Some(_)) => return Err("initial_data requires schema_version 2, 3, 4 or 5".into()),
        (2, Some(data)) => Some(Records::new(data)?),
        (2, None) => {
            return Err(
                "schema_version 2 requires initial_data (use {} for no collections)".into(),
            );
        }
        (3..=5, Some(data)) => {
            let mut records = Records::new(data)?;
            records.expressions = file.schema_version == 5;
            if let Some(declarations) = file.transforms {
                records.transforms = std::sync::Arc::new(transforms.bind(declarations)?);
            }
            records.flow = Some(crate::workflow::Flow::new(
                file.workflow.ok_or(if file.schema_version == 5 {
                    "schema 5 requires workflow"
                } else if file.schema_version == 4 {
                    "schema 4 requires workflow"
                } else {
                    "schema 3 requires workflow"
                })?,
                &records,
            )?);
            if let Some(config) = file.messaging {
                config.install(&mut records)?;
            }
            if let Some(flow) = &records.flow {
                for event in flow.definition.events.values() {
                    if let Some(p) = &event.publish {
                        p.validate_event(&records)?;
                    }
                }
            }
            Some(records)
        }
        (5, None) => return Err("schema 5 requires initial_data".into()),
        (4, None) => return Err("schema 4 requires initial_data".into()),
        (3, None) => return Err("schema 3 requires initial_data".into()),
        _ => return Err("schema_version must be 1, 2, 3, 4 or 5".into()),
    };
    let source = match external {
        Some(text) => Some(parse(text).map_err(|e| format!("OpenAPI: {e}"))?),
        None => file.contract,
    };
    if file.validate_responses && source.is_none() {
        return Err("validate_responses requires an OpenAPI contract".into());
    }
    if strict && source.is_none() {
        return Err("--strict requires an OpenAPI contract".into());
    }
    if source.is_some() && initial.is_none() {
        return Err("OpenAPI requires managed schema 2, 3, 4 or 5 for interaction history".into());
    }
    let contract = source
        .as_ref()
        .map(|root| crate::openapi::Contract::compile(root, strict, file.validate_responses))
        .transpose()
        .map_err(|e| format!("OpenAPI: {e}"))?;
    check_name(&file.name)?;
    if !(1..=MAX_ITEMS).contains(&file.routes.len()) {
        return Err(format!("routes requires 1–{MAX_ITEMS} entries"));
    }
    let mut keys = BTreeSet::new();
    let mut warnings = Vec::new();
    let mut routes = Vec::new();
    for (i, def) in file.routes.into_iter().enumerate() {
        if !keys.insert((def.method.clone(), def.path.clone())) {
            return Err(format!(
                "routes[{i}] duplicate route {} {}",
                def.method, def.path
            ));
        }
        let route = def
            .validate(i, &mut warnings, initial.as_ref())
            .map_err(|e| format!("routes[{i}].{e}"))?;
        if routes.iter().any(|other: &Route| {
            other.method == route.method && crate::engine::ambiguous(&route.path, &other.path)
        }) {
            return Err(format!("routes[{i}] ambiguous path {}", route.path));
        }
        routes.push(route);
    }
    // Keep original route.index for counters even when a literal shadows a template.
    routes.sort_by_key(|r| crate::engine::specificity(&r.path));
    Ok(Scenario {
        contract,
        initial,
        name: file.name,
        routes,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaml_limits() {
        for input in [
            "a: 1\na: 2",
            "a: &a 1\nb: *a",
            "a: !custom hi",
            "a: 1\n---\nb: 2",
            "<<: {a: 1}",
            "a: .inf",
        ] {
            assert!(parse(input).is_err(), "accepted {input}");
        }
        let nested = |n| format!("{}0{}", "[".repeat(n), "]".repeat(n));
        assert!(parse(&nested(64)).is_ok());
        assert!(parse(&nested(65)).is_err());
    }
}
