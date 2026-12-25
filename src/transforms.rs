//! Pure transformations. The operator owns all approvals and script registration.
use crate::{actions::Failure, config::check_name, expression::Budget, script::Script};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const INVALID: Failure = Failure(422, "invalid_transform_input");
const BAD_RESULT: Failure = Failure(500, "invalid_transform_output");
type Conversion = fn(&str) -> Result<Value, Failure>;
pub(crate) type Bindings = BTreeMap<String, Binding>;

#[derive(Clone)]
pub(crate) enum Binding {
    Builtin(&'static Builtin),
    Script(Arc<Script>),
}

impl Binding {
    pub fn check_literal(&self, value: &Value) -> Result<(), Failure> {
        match self {
            Self::Builtin(t) => t.invoke(value).map(|_| ()),
            Self::Script(s) => s.check_input(value).map_err(|(_, e)| e),
        }
    }

    pub fn invoke(&self, value: &Value, budget: &mut Budget) -> Result<Value, Failure> {
        match self {
            Self::Builtin(t) => t.invoke(value),
            Self::Script(s) => s.invoke(value, budget).map_err(|(_, e)| e),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Date,
    NumericReference,
    TextReference,
}

pub(crate) struct Builtin {
    id: &'static str,
    bytes: usize,
    pattern: &'static str,
    output: Output,
    convert: Conversion,
}

static REGISTRY: [Builtin; 3] = [
    Builtin {
        id: "date_ymd@1",
        bytes: 8,
        pattern: "YYYYMMDD",
        output: Output::Date,
        convert: |input| Ok(date(input)?.into()),
    },
    Builtin {
        id: "fixed_reference@1",
        bytes: 18,
        pattern: "CCYYYYMMDDNNNNNNNN",
        output: Output::NumericReference,
        convert: |input| reference(input, false),
    },
    Builtin {
        id: "fixed_reference@2",
        bytes: 18,
        pattern: "CCYYYYMMDDNNNNNNNN",
        output: Output::TextReference,
        convert: |input| reference(input, true),
    },
];

/// Operator approval is independent of the scenario and never serialized.
#[derive(Clone, Default)]
pub struct TransformPolicy {
    builtins: BTreeSet<&'static str>,
    scripts: BTreeMap<String, Arc<Script>>,
}

impl TransformPolicy {
    pub fn new(ids: &[String]) -> Result<Self, String> {
        let mut policy = Self::default();
        for id in ids {
            let item = lookup(id)?;
            if !policy.builtins.insert(item.id) {
                return Err(format!("duplicate transform approval {id}"));
            }
        }
        Ok(policy)
    }

    /// Approve one source snapshot. No file paths enter the registry.
    pub fn register_script(&mut self, source: &str) -> Result<String, String> {
        if self.scripts.len() >= 16 {
            return Err("at most 16 scripts may be registered".into());
        }
        let script = Script::compile(source)?;
        if self.scripts.contains_key(&script.version) {
            return Err("duplicate script version".into());
        }
        let pin = script.pin.clone();
        self.scripts
            .insert(script.version.clone(), Arc::new(script));
        Ok(pin)
    }

    /// All built-ins in stable order, regardless of workspace approvals.
    pub fn bundled() -> Value {
        Value::Array(REGISTRY.iter().map(Builtin::describe).collect())
    }

    pub(crate) fn approved(&self) -> Value {
        Value::Array(
            REGISTRY
                .iter()
                .filter(|t| self.builtins.contains(t.id))
                .map(Builtin::describe)
                .chain(self.scripts.values().map(|s| s.describe()))
                .collect(),
        )
    }

    pub(crate) fn bind(&self, declarations: BTreeMap<String, String>) -> Result<Bindings, String> {
        if !(1..=32).contains(&declarations.len()) {
            return Err("transforms requires 1–32 aliases".into());
        }
        let mut bindings = Bindings::new();
        for (alias, id) in declarations {
            check_name(&alias).map_err(|e| format!("transforms: {e}"))?;
            if let Some((version, _)) = id.split_once(':') {
                let script = self
                    .scripts
                    .get(version)
                    .filter(|s| s.pin == id)
                    .ok_or("script missing or source digest mismatch, check --script files")?;
                bindings.insert(alias, Binding::Script(script.clone()));
                continue;
            }
            let item = lookup(&id)?;
            if !self.builtins.contains(item.id) {
                return Err(format!(
                    "transform {id} requires operator approval (--allow-transform {id})"
                ));
            }
            bindings.insert(alias, Binding::Builtin(item));
        }
        Ok(bindings)
    }
}

pub(crate) fn reserved(name: &str) -> bool {
    REGISTRY
        .iter()
        .any(|t| t.id.split_once('@').is_some_and(|(n, _)| n == name))
}

fn lookup(id: &str) -> Result<&'static Builtin, String> {
    REGISTRY
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| "unknown transform or version, see --list-transforms".into())
}

impl Builtin {
    fn describe(&self) -> Value {
        let output = match self.output {
            Output::Date => json!("string"),
            Output::NumericReference => {
                json!({"country":"string","date":"string","sequence":"integer"})
            }
            Output::TextReference => {
                json!({"country":"string","date":"string","sequence":"string"})
            }
        };
        json!({"id":self.id,"input":{"type":"string","bytes":self.bytes,"pattern":self.pattern},"output":output})
    }

    pub fn returns_string(&self) -> bool {
        self.output == Output::Date
    }

    pub fn invoke(&self, value: &Value) -> Result<Value, Failure> {
        let input = value.as_str().ok_or(Failure(422, "transform_input_type"))?;
        if input.len() != self.bytes || !input.is_ascii() {
            return Err(INVALID);
        }
        let result = (self.convert)(input)?;
        if !self.output.accepts(&result) {
            return Err(BAD_RESULT);
        }
        Ok(result)
    }
}

pub(crate) fn iso(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s.len() == 10
            && s.is_ascii()
            && s.as_bytes()[4] == b'-'
            && s.as_bytes()[7] == b'-'
            && date(&s.replace('-', "")).is_ok()
    })
}

impl Output {
    fn accepts(self, value: &Value) -> bool {
        if self == Self::Date {
            return iso(value);
        }
        value.as_object().is_some_and(|o| o.len() == 3)
            && value["country"]
                .as_str()
                .is_some_and(|s| s.len() == 2 && s.bytes().all(|c| c.is_ascii_uppercase()))
            && iso(&value["date"])
            && match self {
                Self::NumericReference => {
                    value["sequence"].as_u64().is_some_and(|n| n < 100_000_000)
                }
                Self::TextReference => value["sequence"]
                    .as_str()
                    .is_some_and(|s| s.len() == 8 && s.bytes().all(|c| c.is_ascii_digit())),
                Self::Date => false,
            }
    }
}

fn date(raw: &str) -> Result<String, Failure> {
    if raw.len() != 8 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(INVALID);
    }
    let year = raw[..4].parse::<u32>().map_err(|_| INVALID)?;
    let month = raw[4..6].parse::<u8>().map_err(|_| INVALID)?;
    let day = raw[6..].parse::<u8>().map_err(|_| INVALID)?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return Err(INVALID),
    };
    if year == 0 || !(1..=days).contains(&day) {
        return Err(INVALID);
    }
    Ok(format!("{year:04}-{month:02}-{day:02}"))
}

fn reference(raw: &str, preserve: bool) -> Result<Value, Failure> {
    // Check bounds before slicing, including when invoked directly in tests.
    if raw.len() != 18
        || !raw.is_ascii()
        || !raw[..2].bytes().all(|b| b.is_ascii_uppercase())
        || !raw[10..].bytes().all(|b| b.is_ascii_digit())
    {
        return Err(INVALID);
    }
    let sequence = if preserve {
        Value::from(&raw[10..])
    } else {
        Value::from(raw[10..].parse::<u32>().map_err(|_| INVALID)?)
    };
    Ok(json!({"country":&raw[..2],"date":date(&raw[2..10])?,"sequence":sequence}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_width_and_calendar_boundaries() {
        let transform = lookup("date_ymd@1").unwrap();
        for (raw, want) in [
            ("00010101", "0001-01-01"),
            ("20000229", "2000-02-29"),
            ("20240229", "2024-02-29"),
            ("99991231", "9999-12-31"),
        ] {
            assert_eq!(transform.invoke(&json!(raw)), Ok(json!(want)));
        }
        for raw in [
            "19000229",
            "21000229",
            "20260229",
            "20260431",
            "20260010",
            "20261301",
            "20260100",
            "00001231",
            "2026-01-01",
            "2026122",
            "२०२६",
            "2026+112",
        ] {
            assert_eq!(transform.invoke(&json!(raw)), Err(INVALID));
        }
        for raw in [
            "bg2026122500012345",
            "AA202612250001234x",
            "AA20261225000123456",
            "é2026122500012345",
        ] {
            assert_eq!(
                lookup("fixed_reference@1").unwrap().invoke(&json!(raw)),
                Err(INVALID)
            );
        }
    }

    #[test]
    fn invalid_output_rolls_back_the_whole_transaction() {
        static BAD: Builtin = Builtin {
            id: "test",
            bytes: 18,
            pattern: "",
            output: Output::NumericReference,
            convert: |_| Ok(json!({"country":"BG"})),
        };
        let policy = TransformPolicy::new(&["fixed_reference@1".into()]).unwrap();
        let doc=include_str!("../examples/reporting-references.yaml").replace("          - derive:",r#"          - store: { collection: reports, key: "${vars.id}", value: { staged: true } }
          - publish: { exchange: receipts, json: { staged: true } }
          - derive:"#);
        let scenario = crate::config::load_approved(&doc, None, false, &policy).unwrap();
        let mut data = scenario.initial.unwrap();
        std::sync::Arc::make_mut(&mut data.transforms)
            .insert("decode".into(), Binding::Builtin(&BAD));
        let before = serde_json::to_value(data.checkpoint().unwrap()).unwrap();
        let error = scenario.routes[0].rules[0]
            .program
            .run(
                Some(&mut data),
                &Default::default(),
                Some(&json!({"reference":"BG2026122500012345"})),
                None,
                &mut Default::default(),
            )
            .err();
        assert_eq!(error, Some(BAD_RESULT));
        assert_eq!(
            before,
            serde_json::to_value(data.checkpoint().unwrap()).unwrap()
        );
    }

    #[test]
    fn registry_is_unique_and_output_types_are_enforced() {
        let ids = REGISTRY.iter().map(|t| t.id).collect::<BTreeSet<_>>();
        assert_eq!(ids.len(), REGISTRY.len());
        let input = json!("BG2026122500012345");
        let v1 = lookup("fixed_reference@1").unwrap();
        let v2 = lookup("fixed_reference@2").unwrap();
        assert_eq!(
            v1.invoke(&input),
            Ok(json!({"country":"BG","date":"2026-12-25","sequence":12345}))
        );
        assert_eq!(
            v2.invoke(&input),
            Ok(json!({"country":"BG","date":"2026-12-25","sequence":"00012345"}))
        );
        let wrong = Builtin {
            convert: v1.convert,
            ..*v2
        };
        assert_eq!(wrong.invoke(&input), Err(BAD_RESULT));
    }
}
