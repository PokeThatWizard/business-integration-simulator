use serde_json::Value;
use std::collections::BTreeMap;

use crate::actions::{Program, Records};

pub struct Scenario {
    pub(crate) contract: Option<crate::openapi::Contract>,
    pub(crate) initial: Option<Records>,
    pub(crate) routes: Vec<Route>,
    pub(crate) name: String,
    pub(crate) warnings: Vec<String>,
}

impl Scenario {
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub(crate) fn route(&self, path: &str, method: &str) -> Result<&Route, Miss> {
        let mut allowed = Vec::new();
        for route in &self.routes {
            if route.matches_path(path) {
                if route.method == method {
                    return Ok(route);
                }
                allowed.push(route.method.as_str());
            }
        }
        if allowed.is_empty() {
            Err(Miss::Path)
        } else {
            allowed.sort_unstable();
            Err(Miss::Method(allowed.join(", ")))
        }
    }
}

pub(crate) enum Miss {
    Path,
    Method(String),
}

pub(crate) struct Route {
    pub index: usize,
    pub method: String,
    pub path: String,
    pub rules: Vec<Rule>,
    pub fallback: Option<Reply>,
}

pub(crate) struct Rule {
    pub name: String,
    pub priority: i32,
    pub conditions: Conditions,
    pub program: Program,
}

#[derive(Clone, Debug)]
pub(crate) struct Reply {
    pub status: u16,
    pub json: Option<Vec<u8>>,
}

pub(crate) type Fields = BTreeMap<String, String>;

#[derive(Default, Debug, PartialEq)]
pub(crate) struct Conditions {
    pub record: Option<crate::workflow::RecordMatch>,
    pub request_number: Option<u64>,
    pub headers: Fields,
    pub query: Fields,
    pub json: Option<Value>,
}

impl Conditions {
    // Requires a single occurrence of each requested field. The adapter removes repeats.
    pub fn matches(&self, actual: &Self) -> bool {
        self.record
            .as_ref()
            .is_none_or(|r| actual.record.as_ref() == Some(r))
            && self
                .request_number
                .is_none_or(|n| actual.request_number == Some(n))
            && self.matches_input(actual)
    }

    fn matches_input(&self, actual: &Self) -> bool {
        self.headers
            .iter()
            .all(|(k, v)| actual.headers.get(k) == Some(v))
            && self
                .query
                .iter()
                .all(|(k, v)| actual.query.get(k) == Some(v))
            && self
                .json
                .as_ref()
                .is_none_or(|v| actual.json.as_ref() == Some(v))
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        if matches!((self.request_number,other.request_number),(Some(a),Some(b)) if a!=b) {
            return false;
        }
        if let (Some(a), Some(b)) = (&self.record, &other.record)
            && a.collection == b.collection
            && a.key == b.key
            && a.field == b.field
            && a.equals != b.equals
        {
            return false;
        }
        self.headers
            .iter()
            .all(|(k, v)| other.headers.get(k).is_none_or(|w| w == v))
            && self
                .query
                .iter()
                .all(|(k, v)| other.query.get(k).is_none_or(|w| w == v))
            && (self.json.is_none() || other.json.is_none() || self.json == other.json)
    }
}

pub(crate) enum Decision<'a> {
    Matched(&'a Rule),
    Fallback(Option<&'a Reply>),
}

fn capture<'a>(pattern: &str, path: &'a str) -> Option<&'a str> {
    let prefix = pattern.strip_suffix("{id}")?;
    path.strip_prefix(prefix)
        .filter(|id| crate::actions::valid_key(id))
}

pub(crate) fn overlap(a: &str, b: &str) -> bool {
    a == b || capture(a, b).is_some() || capture(b, a).is_some()
}

impl Route {
    pub fn capture<'a>(&self, path: &'a str) -> Option<&'a str> {
        capture(&self.path, path)
    }

    pub fn matches_path(&self, path: &str) -> bool {
        if self.path.ends_with("/{id}") {
            self.capture(path).is_some()
        } else {
            self.path == path
        }
    }

    pub fn needs_json(&self) -> bool {
        self.rules
            .iter()
            .any(|r| r.conditions.json.is_some() || r.program.needs_body())
    }

    pub fn decide(
        &self,
        request: &Conditions,
        records: Option<&Records>,
        path: Option<&str>,
        number: Option<u64>,
    ) -> Decision<'_> {
        match self.rules.iter().find(|r| {
            let when = &r.conditions;
            when.matches_input(request)
                && when.request_number.is_none_or(|n| Some(n) == number)
                && when.record.as_ref().is_none_or(|condition| {
                    records.is_some_and(|data| condition.matches(data, path))
                })
        }) {
            Some(rule) => Decision::Matched(rule),
            None => Decision::Fallback(self.fallback.as_ref()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn selection_agrees_with_independent_scan() {
        // Exhaust the priority pairs and masks. The reference keeps the first maximum
        // in declaration order without sorting or consulting the implementation.
        let priorities = [i32::MIN, -1, 0, 1, i32::MAX];
        for a in priorities {
            for b in priorities {
                for reverse in [false, true] {
                    let mut ordered = [("a", a), ("b", b)];
                    if reverse {
                        ordered.reverse();
                    }
                    let rules: Vec<_> = ordered
                        .iter()
                        .map(|(name, priority)| {
                            json!({
                                "name": name, "priority": priority,
                                "when": {"query": {(*name): "match"}},
                                "actions": [{"respond": {"status": 200}}]
                            })
                        })
                        .collect();
                    let yaml = json!({"schema_version": 1, "name": "priority",
                        "routes": [{"method":"GET", "path":"/", "rules":rules}]})
                    .to_string();
                    let scenario = crate::load(&yaml).unwrap();
                    for mask in 0..4 {
                        let mut request = Conditions::default();
                        let mut expected = None;
                        for (name, priority) in ordered {
                            let bit = if name == "a" { 1 } else { 2 };
                            if mask & bit != 0 {
                                request.query.insert(name.into(), "match".into());
                                if expected.is_none_or(|(_, p)| priority > p) {
                                    expected = Some((name, priority));
                                }
                            }
                        }
                        for _ in 0..2 {
                            let actual = match scenario.routes[0].decide(&request, None, None, None)
                            {
                                Decision::Matched(r) => Some((r.name.as_str(), r.priority)),
                                Decision::Fallback(_) => None,
                            };
                            assert_eq!(actual, expected, "{ordered:?} mask={mask}");
                        }
                    }
                }
            }
        }
    }
}
