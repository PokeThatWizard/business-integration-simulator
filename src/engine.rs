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
            allowed.dedup();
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

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Fault {
    Disconnect,
    MalformedJson,
}

#[derive(Clone, Debug)]
pub(crate) struct Reply {
    pub status: u16,
    pub json: Option<Vec<u8>>,
    pub delay_ms: u32,
    pub fault: Option<Fault>,
}

pub(crate) type Fields = BTreeMap<String, String>;

#[derive(Default, Debug, PartialEq)]
pub(crate) struct Conditions {
    pub expr: Option<Value>,
    pub path: Fields,
    pub record: Option<crate::workflow::RecordMatch>,
    pub request_number: Option<u64>,
    pub headers: Fields,
    pub query: Fields,
    pub json: Option<Value>,
}

impl Conditions {
    // Requires a single occurrence of each requested field. The adapter removes repeats.
    pub fn matches(&self, actual: &Self) -> bool {
        self.expr
            .as_ref()
            .is_none_or(|e| actual.expr.as_ref() == Some(e))
            && self
                .record
                .as_ref()
                .is_none_or(|r| actual.record.as_ref() == Some(r))
            && self
                .request_number
                .is_none_or(|n| actual.request_number == Some(n))
            && self.matches_input(actual)
    }

    fn matches_input(&self, actual: &Self) -> bool {
        self.path.iter().all(|(k, v)| actual.path.get(k) == Some(v))
            && self
                .headers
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
        self.path
            .iter()
            .all(|(k, v)| other.path.get(k).is_none_or(|w| w == v))
            && self
                .headers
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

pub(crate) fn parameter(segment: &str) -> Option<&str> {
    segment.strip_prefix('{')?.strip_suffix('}')
}

pub(crate) fn same_shape(a: &str, b: &str) -> bool {
    a.split('/')
        .map(|s| parameter(s).is_none().then_some(s))
        .eq(b.split('/').map(|s| parameter(s).is_none().then_some(s)))
}

pub(crate) fn specificity(path: &str) -> usize {
    path.matches('{').count()
}

pub(crate) fn ambiguous(a: &str, b: &str) -> bool {
    specificity(a) == specificity(b)
        && a.split('/').count() == b.split('/').count()
        && a.split('/')
            .zip(b.split('/'))
            .all(|(x, y)| match (parameter(x), parameter(y)) {
                (None, None) => x == y,
                (Some(_), Some(_)) => true,
                (Some(_), None) => crate::actions::valid_key(y),
                (None, Some(_)) => crate::actions::valid_key(x),
            })
}

impl Route {
    pub fn capture(&self, path: &str) -> Fields {
        self.path
            .split('/')
            .zip(path.split('/'))
            .filter_map(|(part, value)| {
                parameter(part).map(|name| (name.to_owned(), value.to_owned()))
            })
            .collect()
    }

    pub fn matches_path(&self, path: &str) -> bool {
        if !self.path.contains('{') {
            return self.path == path;
        }
        let mut segments = path.split('/');
        self.path.split('/').all(|part| {
            segments.next().is_some_and(|s| {
                if parameter(part).is_some() {
                    crate::actions::valid_key(s)
                } else {
                    part == s
                }
            })
        }) && segments.next().is_none()
    }

    pub fn needs_json(&self) -> bool {
        self.rules.iter().any(|r| {
            r.conditions.json.is_some() || r.conditions.expr.is_some() || r.program.needs_body()
        })
    }

    pub fn decide(
        &self,
        request: &Conditions,
        records: Option<&Records>,
        number: Option<u64>,
        budget: &mut crate::expression::Budget,
    ) -> Result<Decision<'_>, crate::actions::Failure> {
        for rule in &self.rules {
            let when = &rule.conditions;
            if !when.matches_input(request)
                || when.request_number.is_some_and(|n| Some(n) != number)
                || when
                    .record
                    .as_ref()
                    .is_some_and(|c| !records.is_some_and(|data| c.matches(data, &request.path)))
            {
                continue;
            }
            if let Some(expr) = &when.expr {
                let input = crate::expression::Inputs {
                    path: Some(&request.path),
                    body: request.json.as_ref(),
                    ..Default::default()
                };
                if !crate::expression::predicate(expr, &input, records, budget)? {
                    continue;
                }
            }
            return Ok(Decision::Matched(rule));
        }
        Ok(Decision::Fallback(self.fallback.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn specificity_is_independent_of_declaration_order() {
        let routes = [
            "/{org}/reports/{ref}",
            "/ACME/reports/{ref}",
            "/ACME/reports/latest",
        ];
        for i in 0..3 {
            for j in 0..3 {
                if i == j {
                    continue;
                }
                let rows:Vec<_>=[i,j,3-i-j].map(|index|json!({
                    "path":routes[index],"method":"GET","rules":[{"name":"read","actions":[{"respond":{"status":200}}]}]
                })).into();
                let doc =
                    json!({"name":"paths","schema_version":2,"initial_data":{},"routes":rows});
                let s = crate::load(&doc.to_string()).unwrap();
                for (path, winner) in [
                    ("/ACME/reports/latest", 2),
                    ("/ACME/reports/1", 1),
                    ("/other/reports/latest", 0),
                ] {
                    let selected = s.route(path, "GET").ok().unwrap();
                    assert_eq!(selected.path, routes[winner]);
                    assert_eq!(doc["routes"][selected.index]["path"], selected.path);
                }
                for bad in [
                    "/ACME/reports/",
                    "/ACME/reports/%2F",
                    "/ACME/reports/..",
                    "/ACME/reports/1/more",
                ] {
                    assert!(matches!(s.route(bad, "GET"), Err(Miss::Path)));
                }
                assert!(
                    matches!(s.route("/ACME/reports/latest","POST"),Err(Miss::Method(allow)) if allow=="GET")
                );
            }
        }
        assert!(ambiguous(
            "/{org}/reports/latest",
            "/ACME/reports/{reference}"
        ));
        assert!(!ambiguous(
            "/{org}/reports/latest",
            "/ACME/forms/{reference}"
        ));
    }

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
                            let actual = match scenario.routes[0]
                                .decide(&request, None, None, &mut Default::default())
                                .unwrap()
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
