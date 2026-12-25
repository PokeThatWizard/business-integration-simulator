//! Pure schema 5 expressions. The caller owns the clock, staged state and budget.
use crate::{
    MAX_BYTES,
    actions::{Failure, Records},
    decimal::Decimal,
    engine::Fields,
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, Failure>;
const TYPE: Failure = Failure(422, "expression_type");
const MISSING: Failure = Failure(422, "expression_missing");
const LIMIT: Failure = Failure(422, "expression_limit");
const DEPTH: usize = 16;

#[derive(Clone, Copy)]
pub(crate) enum Scope<'a> {
    Http(&'a [&'a str], Option<&'a BTreeSet<String>>),
    Message(&'a BTreeSet<String>),
    Event,
    Evidence,
}

#[derive(Default)]
pub(crate) struct Inputs<'a> {
    pub path: Option<&'a Fields>,
    pub body: Option<&'a Value>,
    pub correlation: Option<&'a Value>,
    pub vars: Option<&'a BTreeMap<&'a str, Value>>,
    pub record: Option<&'a Value>,
    pub key: Option<&'a Value>,
    pub entry: Option<&'a Value>,
}

pub(crate) struct Budget {
    nodes: usize,
    rows: usize,
    reads: usize,
    intermediate: usize,
    output: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            nodes: 1024,
            rows: 2048,
            reads: 8 * MAX_BYTES,
            intermediate: 4 * MAX_BYTES,
            output: MAX_BYTES,
        }
    }
}

fn charge(left: &mut usize, n: usize) -> Result<()> {
    *left = left.checked_sub(n).ok_or(LIMIT)?;
    Ok(())
}
impl Budget {
    pub fn render(&mut self, n: usize) -> Result<()> {
        charge(&mut self.output, n)
    }
}

#[derive(Deserialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Op {
    Get,
    Exists,
    Literal,
    Count,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    If,
    All,
    Any,
    Not,
    Trim,
    Upper,
    Lower,
    Concat,
    NowMs,
    AddMs,
    UtcDay,
    Add,
    Sub,
    Mul,
    Div,
    Round,
    DecEq,
    DecLt,
    Find,
    Unique,
    Transform,
}

fn operation(value: &Value) -> Result<(Op, &[Value])> {
    use Op::*;
    let map = value.as_object().filter(|m| m.len() == 1).ok_or(TYPE)?;
    let (name, args) = map.iter().next().ok_or(TYPE)?;
    let op =
        Op::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(name))
            .map_err(|_| TYPE)?;
    let args = args.as_array().ok_or(TYPE)?;
    let ok = match op {
        Get | Exists => (1..=16).contains(&args.len()),
        All | Any | Concat => (1..=32).contains(&args.len()),
        NowMs => args.is_empty(),
        Count | Literal | Not | Upper | Lower | Trim | UtcDay | Unique => args.len() == 1,
        If | Find => args.len() == 3,
        _ => args.len() == 2,
    };
    if !ok {
        return Err(TYPE);
    }
    Ok((op, args))
}

fn path_ok(path: &[Value]) -> bool {
    path.len() <= 16
        && path
            .iter()
            .all(|v| v.as_str().is_some_and(|s| !s.is_empty()) || v.is_u64())
}

fn available(scope: Scope<'_>, path: &[Value]) -> bool {
    let name = path.get(1).and_then(Value::as_str);
    match (scope, path[0].as_str()) {
        (Scope::Http(..) | Scope::Message(_), Some("body")) => true,
        (Scope::Http(keys, _), Some("path")) => {
            path.len() == 2 && name.is_some_and(|k| keys.contains(&k))
        }
        (Scope::Http(_, Some(vars)) | Scope::Message(vars), Some("vars")) => {
            name.is_some_and(|k| vars.contains(k))
        }
        (Scope::Message(_), Some("correlation")) => path.len() == 1,
        (Scope::Event, Some("record")) => true,
        (Scope::Event, Some("key")) => path.len() == 1,
        (Scope::Evidence, Some("entry")) => true,
        _ => false,
    }
}

// Called after walk has checked arity, scope, depth and all nested bindings.
fn check_transform_input(
    value: &Value,
    data: &Records,
    transform: &crate::transforms::Binding,
) -> std::result::Result<(), String> {
    use Op::*;
    let literal = |v: &Value| {
        transform
            .check_literal(v)
            .map_err(|e| format!("transform literal: {}", e.1))
    };
    if !value.is_object() {
        return literal(value);
    }
    let (op, args) = operation(value).map_err(|_| "invalid transform argument")?;
    match op {
        Literal => literal(&args[0]),
        If => {
            check_transform_input(&args[1], data, transform)?;
            check_transform_input(&args[2], data, transform)
        }
        Get | Unique => Ok(()),
        _ if matches!(transform, crate::transforms::Binding::Script(_)) => {
            Err("script requires an input object from get or literal".into())
        }
        Trim | Upper | Lower | Concat | Add | Sub | Mul | Div | Round => Ok(()),
        Transform
            if args[0]
                .as_str()
                .and_then(|alias| data.transforms.get(alias))
                .is_some_and(
                    |t| matches!(t,crate::transforms::Binding::Builtin(b) if b.returns_string()),
                ) =>
        {
            Ok(())
        }
        _ => Err("transform requires a string input".into()),
    }
}

// Validate every branch, including ones that short-circuit at runtime.
pub fn validate(
    v: &Value,
    scope: Scope<'_>,
    data: Option<&Records>,
) -> std::result::Result<(), String> {
    fn walk(
        v: &Value,
        scope: Scope<'_>,
        data: Option<&Records>,
        depth: usize,
        nodes: &mut usize,
    ) -> std::result::Result<(), String> {
        if depth > DEPTH || *nodes == 0 {
            return Err("expression exceeds depth 16 or 1024 nodes".into());
        }
        *nodes -= 1;
        if !v.is_object() {
            return if v.is_array() {
                Err("use literal for array constants".into())
            } else {
                Ok(())
            };
        }
        let (op, args) =
            operation(v).map_err(|_| "invalid expression operator or argument count")?;
        match op {
            Op::Literal => return Ok(()),
            Op::Get | Op::Exists => {
                if !path_ok(args) || !available(scope, args) {
                    return Err("invalid or unavailable expression path".into());
                }
                return Ok(());
            }
            Op::Transform => {
                let records = data.ok_or("transforms unavailable in history assertions")?;
                let implementation = args[0]
                    .as_str()
                    .and_then(|name| records.transforms.get(name))
                    .ok_or("transform requires a declared alias")?;
                walk(&args[1], scope, data, depth + 1, nodes)?;
                return check_transform_input(&args[1], records, implementation);
            }
            Op::Find => {
                if !args[0]
                    .as_str()
                    .is_some_and(|name| data.is_some_and(|r| r.has_collection(name)))
                    || !args[1]
                        .as_array()
                        .is_some_and(|p| !p.is_empty() && path_ok(p))
                {
                    return Err("find requires a declared collection and a field path".into());
                }
                return walk(&args[2], scope, data, depth + 1, nodes);
            }
            Op::NowMs if data.is_none() => {
                return Err("clock unavailable in history assertions".into());
            }
            _ => {}
        }
        for arg in args {
            walk(arg, scope, data, depth + 1, nodes)?
        }
        Ok(())
    }
    walk(v, scope, data, 1, &mut 1024)
}

pub fn template(v: &Value, scope: Scope<'_>, data: &Records) -> std::result::Result<(), String> {
    match v {
        Value::Object(m) if m.contains_key("$expr") => {
            if m.len() != 1 {
                return Err("$expr must occupy the entire value".into());
            }
            validate(&m["$expr"], scope, Some(data))
        }
        Value::Object(m) => m.values().try_for_each(|v| template(v, scope, data)),
        Value::Array(a) => a.iter().try_for_each(|v| template(v, scope, data)),
        _ => Ok(()),
    }
}

fn select<'a>(mut value: &'a Value, path: &[Value]) -> Result<Option<&'a Value>> {
    for p in path {
        let next = match value {
            Value::Object(m) => m.get(p.as_str().ok_or(TYPE)?),
            Value::Array(a) => a.get(usize::try_from(p.as_u64().ok_or(TYPE)?).map_err(|_| TYPE)?),
            _ => return Err(TYPE),
        };
        let Some(next) = next else { return Ok(None) };
        value = next;
    }
    Ok(Some(value))
}

impl Inputs<'_> {
    fn read(&self, path: &[Value], exists: bool) -> Result<Value> {
        let mut tail = &path[1..];
        let root = match path[0].as_str().ok_or(TYPE)? {
            "path" => {
                let field = self.path.and_then(|m| m.get(path.get(1)?.as_str()?));
                return if exists {
                    Ok(field.is_some().into())
                } else {
                    field.cloned().map(Value::String).ok_or(MISSING)
                };
            }
            "vars" => {
                let (name, rest) = tail.split_first().ok_or(TYPE)?;
                tail = rest;
                self.vars.and_then(|m| m.get(name.as_str()?))
            }
            "body" => self.body,
            "record" => self.record,
            "key" => self.key,
            "correlation" => self.correlation,
            "entry" => self.entry,
            _ => return Err(TYPE),
        };
        let found = match root {
            Some(value) => select(value, tail)?,
            None => None,
        };
        if exists {
            Ok(found.is_some().into())
        } else {
            found.cloned().ok_or(MISSING)
        }
    }
}

fn boolean(v: &Value) -> Result<bool> {
    v.as_bool().ok_or(TYPE)
}
fn integer(v: &Value) -> Result<u64> {
    v.as_u64().ok_or(TYPE)
}
fn text(v: &Value) -> Result<&str> {
    v.as_str().ok_or(TYPE)
}
fn decimal(v: &Value) -> Result<Decimal> {
    Decimal::parse(text(v)?)
}

fn equal(a: &Value, b: &Value) -> Result<bool> {
    if !a.is_null() && !b.is_null() && std::mem::discriminant(a) != std::mem::discriminant(b) {
        return Err(TYPE);
    }
    Ok(a == b)
}

pub fn predicate(
    v: &Value,
    input: &Inputs<'_>,
    state: Option<&Records>,
    budget: &mut Budget,
) -> Result<bool> {
    boolean(&evaluate(v, input, state, budget)?)
}

pub fn evaluate(
    v: &Value,
    input: &Inputs<'_>,
    state: Option<&Records>,
    budget: &mut Budget,
) -> Result<Value> {
    charge(&mut budget.nodes, 1)?;
    let result = if v.is_object() {
        apply(v, input, state, budget)?
    } else {
        v.clone()
    };
    let len = serde_json::to_vec(&result).map_err(|_| LIMIT)?.len();
    charge(&mut budget.intermediate, len)?;
    Ok(result)
}

fn apply(
    v: &Value,
    input: &Inputs<'_>,
    state: Option<&Records>,
    budget: &mut Budget,
) -> Result<Value> {
    use Op::*;
    let (op, args) = operation(v)?;
    let mut eval = |arg: &Value| evaluate(arg, input, state, budget);
    Ok(match op {
        Get | Exists => input.read(args, op == Exists)?,
        Literal => args[0].clone(),
        If => {
            let test = boolean(&eval(&args[0])?)?;
            eval(&args[if test { 1 } else { 2 }])?
        }
        All | Any => {
            for arg in args {
                if boolean(&eval(arg)?)? == (op == Any) {
                    return Ok((op == Any).into());
                }
            }
            (op == All).into()
        }
        Not => (!boolean(&eval(&args[0])?)?).into(),
        Count => eval(&args[0])?.as_array().ok_or(TYPE)?.len().into(),
        Unique => {
            let list = eval(&args[0])?;
            match list.as_array().ok_or(TYPE)?.as_slice() {
                [] => Value::Null,
                [item] => item.clone(),
                _ => return Err(Failure(422, "ambiguous_match")),
            }
        }
        Transform => {
            let implementation = state
                .ok_or(TYPE)?
                .transforms
                .get(text(&args[0])?)
                .ok_or(TYPE)?;
            let value = eval(&args[1])?;
            implementation.invoke(&value, budget)?
        }
        Find => {
            let target = eval(&args[2])?;
            let items = state.ok_or(TYPE)?.collection(text(&args[0])?).ok_or(TYPE)?;
            let path = args[1].as_array().ok_or(TYPE)?;
            let mut keys = Vec::new();
            for (key, bytes) in items {
                charge(&mut budget.rows, 1)?;
                charge(&mut budget.reads, bytes.len())?;
                let row: Value = serde_json::from_slice(bytes).map_err(|_| TYPE)?;
                if equal(select(&row, path)?.ok_or(MISSING)?, &target)? {
                    keys.push(Value::String(key.clone()));
                }
            }
            Value::Array(keys)
        }
        Concat => {
            let mut output = String::new();
            for arg in args {
                output.push_str(text(&eval(arg)?)?);
            }
            output.into()
        }
        Trim | Upper | Lower => {
            let value = eval(&args[0])?;
            let s = text(&value)?;
            match op {
                Trim => s.trim().into(),
                Upper => s.to_uppercase().into(),
                _ => s.to_lowercase().into(),
            }
        }
        NowMs => state.and_then(|r| r.flow.as_ref()).ok_or(TYPE)?.now.into(),
        UtcDay => (integer(&eval(&args[0])?)? / 86_400_000).into(),
        _ => {
            let a = eval(&args[0])?;
            let b = eval(&args[1])?;
            match op {
                Eq | Ne => (equal(&a, &b)? == (op == Eq)).into(),
                Lt => (integer(&a)? < integer(&b)?).into(),
                Le => (integer(&a)? <= integer(&b)?).into(),
                Gt => (integer(&a)? > integer(&b)?).into(),
                Ge => (integer(&a)? >= integer(&b)?).into(),
                AddMs => integer(&a)?
                    .checked_add(integer(&b)?)
                    .ok_or(Failure(422, "time_overflow"))?
                    .into(),
                DecEq => (decimal(&a)? == decimal(&b)?).into(),
                DecLt => (decimal(&a)? < decimal(&b)?).into(),
                Add => decimal(&a)?.add(decimal(&b)?)?.text().into(),
                Sub => decimal(&a)?.sub(decimal(&b)?)?.text().into(),
                Mul => decimal(&a)?.mul(decimal(&b)?)?.text().into(),
                Div => decimal(&a)?.div(decimal(&b)?)?.text().into(),
                Round => decimal(&a)?.round(integer(&b)?)?.text().into(),
                _ => return Err(TYPE),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn transform_input_shares_the_transaction_budget() {
        let policy = crate::TransformPolicy::new(&["fixed_reference@1".into()]).unwrap();
        let scenario = crate::config::load_approved(
            include_str!("../examples/reporting-references.yaml"),
            None,
            false,
            &policy,
        )
        .unwrap();
        let mut data = scenario.initial.unwrap();
        let before = serde_json::to_value(data.checkpoint().unwrap()).unwrap();
        let mut budget = Budget {
            nodes: 1,
            ..Default::default()
        };
        let error = scenario.routes[0].rules[0]
            .program
            .run(
                Some(&mut data),
                &Default::default(),
                Some(&json!({"reference":"BG2026122500012345"})),
                None,
                &mut budget,
            )
            .err();
        assert_eq!(error, Some(LIMIT));
        assert_eq!(
            before,
            serde_json::to_value(data.checkpoint().unwrap()).unwrap()
        );
    }

    fn run(expr: Value, body: &Value) -> Result<Value> {
        validate(&expr, Scope::Http(&[], None), None).unwrap();
        evaluate(
            &expr,
            &Inputs {
                body: Some(body),
                ..Default::default()
            },
            None,
            &mut Budget::default(),
        )
    }
    #[test]
    fn missing_null_types_and_lazy_paths() {
        let body = json!({"field":null,"list":[{"value":" AbC "}],"n":1});
        let eval = |e| run(e, &body);
        assert_eq!(eval(json!({"get":["body","field"]})), Ok(Value::Null));
        assert_eq!(eval(json!({"exists":["body","field"]})), Ok(true.into()));
        assert_eq!(eval(json!({"exists":["body","list",1]})), Ok(false.into()));
        assert_eq!(eval(json!({"get":["body","absent"]})), Err(MISSING));
        assert_eq!(eval(json!({"get":["body","list","0"]})), Err(TYPE));
        assert_eq!(eval(json!({"eq":[1,"1"]})), Err(TYPE));
        assert_eq!(eval(json!({"if":[1,false,true]})), Err(TYPE));
        assert_eq!(
            eval(json!({"any":[true,{"get":["body","missing"]}]})),
            Ok(true.into())
        );
        assert_eq!(
            eval(json!({"all":[false,{"div":["1","0"]}]})),
            Ok(false.into())
        );
        assert_eq!(
            eval(
                json!({"if":[{"not":[false]},{"concat":["id-",{"lower":[{"trim":[{"get":["body","list",0,"value"]}]}]}]},{"div":["1","0"]}]})
            ),
            Ok("id-abc".into())
        );
        assert_eq!(
            eval(json!({"dec_eq":[{"add":["0.1","0.2"]},"0.30"]})),
            Ok(true.into())
        );
        assert_eq!(eval(json!({"dec_lt":["2","10"]})), Ok(true.into()));
        assert_eq!(eval(json!({"utc_day":[86399999]})), Ok(0.into()));
        assert_eq!(
            eval(json!({"utc_day":[{"add_ms":[86399999,1]}]})),
            Ok(1.into())
        );
        assert_eq!(
            eval(json!({"add_ms":[u64::MAX,1]})),
            Err(Failure(422, "time_overflow"))
        );
    }

    #[test]
    fn nesting_nodes_and_byte_limits() {
        let mut v = json!(true);
        for _ in 1..16 {
            v = json!({"not":[v]});
        }
        assert!(validate(&v, Scope::Event, None).is_ok());
        assert!(validate(&json!({"not":[v]}), Scope::Event, None).is_err());
        let mut budget = Budget::default();
        for _ in 0..1024 {
            evaluate(&Value::Null, &Inputs::default(), None, &mut budget).unwrap();
        }
        assert_eq!(
            evaluate(&Value::Null, &Inputs::default(), None, &mut budget),
            Err(LIMIT)
        );
        budget.render(MAX_BYTES).unwrap();
        assert_eq!(budget.render(1), Err(LIMIT));
        let mut budget = Budget::default();
        let big = Value::String("x".repeat(MAX_BYTES - 2));
        for _ in 0..4 {
            evaluate(&big, &Inputs::default(), None, &mut budget).unwrap();
        }
        assert_eq!(
            evaluate(&json!(0), &Inputs::default(), None, &mut budget),
            Err(LIMIT)
        );
    }

    #[test]
    fn two_full_searches_then_abort_before_partial_matches() {
        let query = json!({"find":["c",["n"],1]});
        let mut data = Records::new(BTreeMap::from([("c".into(), BTreeMap::new())])).unwrap();
        for i in (0..1024).rev() {
            let row = json!({"n":u8::from(i==1023),"s":"a".repeat(4082)});
            let bytes = serde_json::to_vec(&row).unwrap();
            assert_eq!(bytes.len(), 4096);
            data.store("c", format!("{i:04}"), bytes).unwrap();
        }
        let mut budget = Budget::default();
        for _ in 0..2 {
            assert_eq!(
                evaluate(&query, &Inputs::default(), Some(&data), &mut budget),
                Ok(json!(["1023"]))
            );
        }
        assert_eq!((budget.rows, budget.reads), (0, 0));
        assert_eq!(
            evaluate(&query, &Inputs::default(), Some(&data), &mut budget),
            Err(LIMIT)
        );
        budget.rows = 1;
        assert_eq!(
            evaluate(&query, &Inputs::default(), Some(&data), &mut budget),
            Err(LIMIT)
        );
    }

    #[test]
    fn key_order_and_ambiguity_are_independent_of_insertion_order() {
        for keys in [["2", "10", "b"], ["b", "10", "2"]] {
            let mut data = Records::new(BTreeMap::from([("c".into(), BTreeMap::new())])).unwrap();
            let query = json!({"find":["c",["n"],1]});
            let unique = json!({"unique":[query]});
            let run = |expr: &Value, state: &Records| {
                evaluate(
                    expr,
                    &Inputs::default(),
                    Some(state),
                    &mut Budget::default(),
                )
            };
            assert_eq!(run(&unique, &data), Ok(Value::Null));
            for key in keys {
                data.store("c", key.into(), br#"{"n":1}"#.to_vec()).unwrap();
            }
            assert_eq!(run(&query, &data), Ok(json!(["10", "2", "b"])));
            assert_eq!(run(&unique, &data), Err(Failure(422, "ambiguous_match")));
        }
    }
}
