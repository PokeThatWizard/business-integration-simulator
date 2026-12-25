//! A closed set of scalar operations. Compiled programs have no host or instance handles.
use crate::{
    actions::Failure,
    decimal::Decimal,
    expression::{self, Budget, Inputs},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MAX_SOURCE: usize = 16 * 1024;
const MAX_STRING: usize = 256;
const MAX_BINDINGS: usize = 32;
const MAX_NODES: usize = 256;
const INPUT: Failure = Failure(422, "invalid_script_input");
const OUTPUT: Failure = Failure(500, "invalid_script_output");

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    String,
    Decimal,
    Boolean,
    Date,
}

impl Kind {
    fn parse(name: &str) -> Result<Self, String> {
        match name {
            "string" => Ok(Self::String),
            "decimal" => Ok(Self::Decimal),
            "boolean" => Ok(Self::Boolean),
            "date" => Ok(Self::Date),
            _ => Err("expected string, boolean, decimal or date".into()),
        }
    }

    fn accepts(self, v: &Value) -> bool {
        match self {
            Self::Boolean => v.is_boolean(),
            Self::String => v.as_str().is_some_and(|s| s.len() <= MAX_STRING),
            Self::Decimal => v.as_str().is_some_and(|s| Decimal::parse(s).is_ok()),
            Self::Date => crate::transforms::iso(v),
        }
    }
}

struct Step {
    line: usize,
    name: String,
    expr: Value,
    kind: Kind,
    export: bool,
}

pub(crate) struct Script {
    pub version: String,
    pub pin: String,
    header: usize,
    inputs: BTreeMap<String, (Kind, usize)>,
    steps: Vec<Step>,
}

fn identifier(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphabetic()
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && !matches!(s, "true" | "false")
}

fn version_id(line: &str) -> Result<String, String> {
    let mut words = line.split_whitespace();
    if words.next() != Some("script") {
        return Err("expected script name@version".into());
    }
    let version = words.next().ok_or("expected script name@version")?;
    let (name, number) = version
        .split_once('@')
        .ok_or("expected script name@version")?;
    if crate::transforms::reserved(name) {
        return Err("reserved script name".into());
    }
    if words.next().is_some()
        || !identifier(name)
        || !number
            .as_bytes()
            .first()
            .is_some_and(|b| matches!(b, b'1'..=b'9'))
        || number.parse::<u32>().is_err()
    {
        return Err("expected script name@positive-version".into());
    }
    Ok(version.to_owned())
}

impl Script {
    pub fn compile(text: &str) -> Result<Self, String> {
        if text.len() > MAX_SOURCE {
            return Err("script exceeds 16 KiB".into());
        }
        let source = text.replace("\r\n", "\n");
        let mut lines = source
            .lines()
            .enumerate()
            .map(|(i, s)| (i + 1, s.trim()))
            .filter(|(_, s)| !s.is_empty() && !s.starts_with('#'));
        let (first, header) = lines.next().ok_or("missing script header")?;
        let version = version_id(header).map_err(|e| format!("line {first}: {e}"))?;
        let pin = format!(
            "{version}:{}",
            crate::access::fingerprint(source.as_bytes())
        );
        let mut script = Self {
            version,
            pin,
            header: first,
            inputs: BTreeMap::new(),
            steps: Vec::new(),
        };
        let mut names = BTreeMap::new();
        let mut remaining = MAX_NODES;
        for (line, statement) in lines {
            script
                .statement(statement, line, &mut names, &mut remaining)
                .map_err(|e| format!("line {line}: {e}"))?;
        }
        if script.inputs.is_empty() || !script.steps.iter().any(|s| s.export) {
            return Err(format!("line {first}: expected inputs and outputs"));
        }
        Ok(script)
    }

    fn statement(
        &mut self,
        source: &str,
        line: usize,
        names: &mut BTreeMap<String, Kind>,
        remaining: &mut usize,
    ) -> Result<(), String> {
        if names.len() >= MAX_BINDINGS {
            return Err("script exceeds 32 bindings".into());
        }
        let (left, right) = source
            .split_once('=')
            .map_or((source, None), |(a, b)| (a, Some(b)));
        let words: Vec<_> = left.split_whitespace().collect();
        let name = *words.get(1).ok_or("missing name")?;
        if !identifier(name) || names.contains_key(name) {
            return Err("invalid or duplicate name".into());
        }
        let kind = match (words.as_slice(), right) {
            (["input", _, ty], None) if self.steps.is_empty() => {
                let kind = Kind::parse(ty)?;
                self.inputs.insert(name.into(), (kind, line));
                kind
            }
            (["let", _] | ["output", _, _], Some(rhs)) => {
                let mut parser = Parser {
                    rest: rhs,
                    names,
                    remaining,
                };
                let (expr, kind) = parser.value(1)?;
                if !parser.rest.trim().is_empty() {
                    return Err("unexpected trailing text".into());
                }
                let export = words[0] == "output";
                if export && Kind::parse(words[2])? != kind {
                    return Err("incompatible output type".into());
                }
                self.steps.push(Step {
                    line,
                    name: name.into(),
                    expr,
                    kind,
                    export,
                });
                kind
            }
            _ => {
                return Err(
                    "expected input declarations followed by let or output assignments".into(),
                );
            }
        };
        names.insert(name.into(), kind);
        Ok(())
    }

    pub fn describe(&self) -> Value {
        let fields = self
            .inputs
            .iter()
            .map(|(k, (ty, _))| (k, ty))
            .collect::<BTreeMap<_, _>>();
        let output = self
            .steps
            .iter()
            .filter(|s| s.export)
            .map(|s| (&s.name, s.kind))
            .collect::<BTreeMap<_, _>>();
        json!({"id":self.pin,"kind":"script","input":{"type":"object","fields":fields},"output":output})
    }

    pub fn check_input(&self, input: &Value) -> Result<(), (usize, Failure)> {
        if input.as_object().map(|m| m.len()) != Some(self.inputs.len()) {
            return Err((self.header, INPUT));
        }
        for (name, (ty, line)) in &self.inputs {
            if !ty.accepts(&input[name]) {
                return Err((*line, INPUT));
            }
        }
        Ok(())
    }

    pub fn invoke(&self, input: &Value, budget: &mut Budget) -> Result<Value, (usize, Failure)> {
        self.check_input(input)?;
        let mut locals = BTreeMap::new();
        for name in self.inputs.keys() {
            locals.insert(name.as_str(), input[name].clone());
        }
        let mut result = serde_json::Map::new();
        for step in &self.steps {
            let args = Inputs {
                vars: Some(&locals),
                ..Default::default()
            };
            let value = expression::evaluate(&step.expr, &args, None, budget)
                .map_err(|e| (step.line, e))?;
            if !step.kind.accepts(&value) {
                return Err((step.line, OUTPUT));
            }
            if step.export {
                result.insert(step.name.clone(), value.clone());
            }
            locals.insert(step.name.as_str(), value);
        }
        Ok(Value::Object(result))
    }
}

/// Check the same program used at runtime against independent input/expected pairs.
pub fn check_script(source: &str, fixtures: Option<&str>) -> Result<Value, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Case {
        input: Value,
        expected: Value,
    }
    let script = Script::compile(source)?;
    let mut report = script.describe();
    if let Some(text) = fixtures {
        let cases: Vec<Case> =
            serde_json::from_value(crate::config::parse(text)?).map_err(|e| e.to_string())?;
        if !(1..=128).contains(&cases.len()) {
            return Err("expected 1–128 script fixtures".into());
        }
        for (i, case) in cases.iter().enumerate() {
            let index = i + 1;
            let actual = script
                .invoke(&case.input, &mut Budget::default())
                .map_err(|(line, e)| format!("fixture {index}, line {line}: {}", e.1))?;
            if actual != case.expected {
                return Err(format!("fixture {index}: result differs from expected"));
            }
        }
        report["passed"] = json!(cases.len());
    }
    Ok(report)
}

// One expression per line. Compile calls to existing evaluator nodes. No dynamic dispatch.
struct Parser<'a> {
    rest: &'a str,
    names: &'a BTreeMap<String, Kind>,
    remaining: &'a mut usize,
}

impl Parser<'_> {
    fn take(&mut self, ch: char) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(next) = self.rest.strip_prefix(ch) {
            self.rest = next;
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: usize) -> Result<(Value, Kind), String> {
        if depth > 12 || *self.remaining == 0 {
            return Err("script exceeds depth 12 or 256 nodes".into());
        }
        *self.remaining -= 1;
        self.rest = self.rest.trim_start();
        if self.rest.starts_with('"') {
            let mut reader = serde_json::Deserializer::from_str(self.rest).into_iter::<String>();
            let s = reader
                .next()
                .and_then(Result::ok)
                .ok_or("invalid quoted string")?;
            self.rest = &self.rest[reader.byte_offset()..];
            if s.len() > MAX_STRING {
                return Err("string exceeds 256 bytes".into());
            }
            return Ok((s.into(), Kind::String));
        }
        let end = self
            .rest
            .find(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ','))
            .unwrap_or(self.rest.len());
        let token = &self.rest[..end];
        self.rest = &self.rest[end..];
        if self.take('(') {
            let mut args = Vec::new();
            let mut types = Vec::new();
            loop {
                if args.len() == 3 {
                    return Err("too many arguments".into());
                }
                let (v, t) = self.value(depth + 1)?;
                args.push(v);
                types.push(t);
                if self.take(')') {
                    break;
                }
                if !self.take(',') {
                    return Err("expected comma or closing parenthesis".into());
                }
            }
            let kind = signature(token, &types, &mut args)?;
            return Ok((json!({(token):args}), kind));
        }
        match token {
            "true" | "false" => Ok(((token == "true").into(), Kind::Boolean)),
            name if identifier(name) => {
                let ty = *self.names.get(name).ok_or("unknown or forward reference")?;
                Ok((json!({"get":["vars",name]}), ty))
            }
            _ => {
                let n = Decimal::parse(token).map_err(|_| "expected a value or exact decimal")?;
                Ok((n.text().into(), Kind::Decimal))
            }
        }
    }
}

fn signature(op: &str, types: &[Kind], args: &mut [Value]) -> Result<Kind, std::string::String> {
    use Kind::*;
    let kind = match (op, types) {
        ("if", [Boolean, a, b]) if a == b => *a,
        ("eq" | "ne", [Date, String]) if crate::transforms::iso(&args[1]) => Boolean,
        ("eq" | "ne", [String, Date]) if crate::transforms::iso(&args[0]) => Boolean,
        ("eq" | "ne", [a, b]) if a == b && *a != Decimal => Boolean,
        ("all" | "any", [Boolean, Boolean]) | ("not", [Boolean]) => Boolean,
        ("dec_eq" | "dec_lt", [Decimal, Decimal]) => Boolean,
        ("add" | "sub" | "mul" | "div", [Decimal, Decimal]) => Decimal,
        ("round", [Decimal, Decimal]) => {
            let places = args[1]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|n| *n <= 6)
                .ok_or("round places must be a literal 0–6")?;
            args[1] = places.into();
            Decimal
        }
        _ => return Err("forbidden function or incompatible argument types".into()),
    };
    Ok(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TransformPolicy;
    const SOURCE: &str = include_str!("../examples/fees-v1.bis");
    const FIXTURES: &str = include_str!("../examples/fees-v1.yaml");
    const PREFIX: &str = "script calc@1\ninput x decimal\n";

    #[test]
    fn exact_pins_and_fixtures() {
        let lf = SOURCE.replace("\r\n", "\n");
        let report = check_script(&lf, Some(FIXTURES)).unwrap();
        assert_eq!(report["passed"], 4);
        assert_eq!(
            report["id"],
            "fees@1:06102c2c0d7bea63a6bd2723bbfa633c8b2bf59b721dc30ef2e50beb242a7e39"
        );
        assert_eq!(
            report,
            check_script(&lf.replace('\n', "\r\n"), Some(FIXTURES)).unwrap()
        );
        assert_ne!(
            report["id"],
            check_script(&(lf + "# edited"), None).unwrap()["id"]
        );
        assert!(
            check_script(SOURCE, Some(&FIXTURES.replace("WAIVED", "STANDARD")))
                .unwrap_err()
                .contains("fixture 2")
        );
        let error =
            check_script(SOURCE, Some(&FIXTURES.replace("\"100\"", "\"0.000001\""))).unwrap_err();
        assert_eq!(error, "fixture 1, line 12: decimal_inexact");
        let mut policy = TransformPolicy::default();
        policy.register_script(SOURCE).unwrap();
        assert!(policy.register_script(SOURCE).is_err());
        for v in 2..=16 {
            policy
                .register_script(&SOURCE.replace("fees@1", &format!("fees@{v}")))
                .unwrap();
        }
        assert!(
            policy
                .register_script(&SOURCE.replace("fees@1", "fees@17"))
                .is_err()
        );
    }

    #[test]
    fn reject_unsafe_or_ill_typed_source_before_invocation() {
        for expression in [
            "if(false, read(\"file\"), 0)",
            "get(\"body\")",
            "find(x)",
            "random(x)",
            "now_ms()",
            "import(x)",
            "eval(x)",
            "fees(x)",
            "loop(x)",
            "x + 1",
            "x()",
            "later",
            "1.0000001",
            "1e3",
            "div(1)",
            "add(1,2,3,4)",
            "round(x,7)",
            "if(true,1,false)",
            "mul(x,\"2\")",
            "true",
            "x trailing",
            "\"unclosed",
        ] {
            let error = check_script(
                &format!("{PREFIX}output total decimal = {expression}"),
                None,
            )
            .unwrap_err();
            assert!(error.starts_with("line 3:"), "{expression}: {error}");
        }
        for change in [
            "fees@01",
            "fees@0",
            "invalid.path@1",
            "fixed_reference@3",
            "fees",
            "fees@4294967296",
        ] {
            assert!(check_script(&SOURCE.replace("fees@1", change), None).is_err());
        }
        for change in [
            "input x string",
            "let x = 1",
            "output x decimal = 1",
            "output a unknown = x",
            "let a = 1\ninput y decimal",
        ] {
            assert!(
                check_script(&format!("{PREFIX}{change}\noutput value decimal = x"), None).is_err()
            );
        }
    }

    #[test]
    fn bounded_memory_depth_work_and_results() {
        let simple = format!("{PREFIX}output value decimal = x\n");
        let padded = format!("{simple}#{}", " ".repeat(MAX_SOURCE - simple.len() - 1));
        check_script(&padded, None).unwrap();
        assert!(check_script(&(padded + " "), None).is_err());
        let nested = |n| format!("{}x{}", "add(0,".repeat(n), ")".repeat(n));
        check_script(&simple.replace("= x", &format!("= {}", nested(11))), None).unwrap();
        assert!(check_script(&simple.replace("= x", &format!("= {}", nested(12))), None).is_err());
        let many = (0..12)
            .map(|i| format!("let var{i} = {}\n", nested(11)))
            .collect::<String>();
        assert!(
            check_script(&(simple.clone() + &many), None)
                .unwrap_err()
                .contains("256 nodes")
        );
        let mut script = Script::compile(&simple).unwrap();
        let mut budget = Budget::default();
        for _ in 0..1024 {
            script.invoke(&json!({"x":"1"}), &mut budget).unwrap();
        }
        assert_eq!(
            script.invoke(&json!({"x":"1"}), &mut budget),
            Err((3, Failure(422, "expression_limit")))
        );
        script.steps[0].expr = json!(false);
        assert_eq!(
            script.invoke(&json!({"x":"1"}), &mut Budget::default()),
            Err((3, OUTPUT))
        );
        let script = Script::compile(SOURCE).unwrap();
        let input = |s| json!({"amount":"10","currency":s,"submitted":"2024-02-29"});
        assert!(script.check_input(&input("a".repeat(256))).is_ok());
        assert_eq!(script.check_input(&input("a".repeat(257))), Err((2, INPUT)));
    }
}
