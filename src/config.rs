use crate::engine::{Conditions, Fields, Reply, Route, Rule, Scenario};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::BTreeSet;

pub const MAX_BYTES: usize = 1024 * 1024;

const MAX_ITEMS: usize = 128;

fn parse(text: &str) -> Result<Value, String> {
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
fn present<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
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
    headers: Option<Fields>,
    #[serde(default, deserialize_with = "present")]
    query: Option<Fields>,
    #[serde(default, deserialize_with = "present")]
    json: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    respond: ResponseDef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResponseDef {
    status: u16,
    #[serde(default, deserialize_with = "present")]
    json: Option<Value>,
}

fn check_name(name: &str) -> Result<(), String> {
    if !(1..=64).contains(&name.len())
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err("name must contain 1–64 ASCII letters, digits, hyphens or underscores".into());
    }
    Ok(())
}

fn valid_path(path: &str) -> bool {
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

impl When {
    fn validate(self) -> Result<Conditions, String> {
        if self.headers.is_none() && self.query.is_none() && self.json.is_none() {
            return Err("when requires headers, query or json".into());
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
            headers,
            query: self.query.unwrap_or_default(),
            json: self.json,
        })
    }
}

impl ResponseDef {
    fn prepare(self) -> Result<Reply, String> {
        if !(200..=599).contains(&self.status) {
            return Err(format!(
                "status must be 200 through 599, got {}",
                self.status
            ));
        }
        if self.json.is_some() && matches!(self.status, 204 | 205 | 304) {
            return Err(format!("status {} forbids a body", self.status));
        }
        let json = self
            .json
            .map(|v| serde_json::to_vec(&v))
            .transpose()
            .map_err(|e| e.to_string())?;
        Ok(Reply {
            status: self.status,
            json,
        })
    }
}

impl RuleDef {
    fn validate(self) -> Result<Rule, String> {
        check_name(&self.name)?;
        let [action]: [Action; 1] = self
            .actions
            .try_into()
            .map_err(|_| "actions requires exactly one respond action")?;
        let reply = action
            .respond
            .prepare()
            .map_err(|e| format!("actions[0].respond.{e}"))?;
        let conditions = self
            .when
            .map(When::validate)
            .transpose()?
            .unwrap_or_default();
        Ok(Rule {
            name: self.name,
            priority: self.priority,
            conditions,
            reply,
        })
    }
}

impl RouteDef {
    fn validate(self, warnings: &mut Vec<String>) -> Result<Route, String> {
        if !matches!(
            self.method.as_str(),
            "GET" | "POST" | "PUT" | "PATCH" | "DELETE"
        ) {
            return Err(format!("unsupported method {:?}", self.method));
        }
        if !valid_path(&self.path) {
            return Err(format!("invalid literal path {:?}", self.path));
        }
        if !(1..=MAX_ITEMS).contains(&self.rules.len()) {
            return Err(format!("rules requires 1–{MAX_ITEMS} entries"));
        }
        let mut names = BTreeSet::new();
        let mut rules = Vec::new();
        for (i, def) in self.rules.into_iter().enumerate() {
            if !names.insert(def.name.clone()) {
                return Err(format!("rules[{i}] duplicate rule name {:?}", def.name));
            }
            let rule = def.validate().map_err(|e| format!("rules[{i}].{e}"))?;
            rules.push(rule);
        }
        let fallback = self
            .fallback
            .map(ResponseDef::prepare)
            .transpose()
            .map_err(|e| format!("fallback.{e}"))?;
        let mut route = Route {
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
fn check_shape(value: &Value, path: &str) -> Result<(), String> {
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
                    check_shape(item, &format!("{path}.{field}[{i}]"))?;
                }
            }
            "respond" | "when" | "fallback" => check_shape(child, &format!("{path}.{field}"))?,
            _ => {}
        }
    }
    Ok(())
}

pub fn load(text: &str) -> Result<Scenario, String> {
    // Resolve YAML scalar types before typed deserialization to avoid string/number coercion.
    let value = parse(text)?;
    check_shape(&value, "scenario")?;
    let file: File = serde_path_to_error::deserialize(value).map_err(|e| e.to_string())?;
    if file.schema_version != 1 {
        return Err("schema_version must be 1".into());
    }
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
        routes.push(
            def.validate(&mut warnings)
                .map_err(|e| format!("routes[{i}].{e}"))?,
        );
    }
    Ok(Scenario {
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
