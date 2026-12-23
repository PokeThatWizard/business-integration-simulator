//! Bounded request schemas. Resolve local references only during compilation.
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_WARNINGS: usize = 16;
const MAX_STEPS: usize = 65_536;

pub(crate) type Object = Map<String, Value>;

pub(crate) fn object(value: &Value) -> Result<&Object, String> {
    value.as_object().ok_or_else(|| "expected a mapping".into())
}

pub(crate) fn string<'a>(fields: &'a Object, key: &str) -> Result<&'a str, String> {
    fields
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{key} requires a nonempty string"))
}

pub(crate) fn boolean(fields: &Object, key: &str, default: bool) -> Result<bool, String> {
    fields.get(key).map_or(Ok(default), |v| {
        v.as_bool()
            .ok_or_else(|| format!("{key} requires a boolean"))
    })
}

pub(crate) fn supported(fields: &Object, keys: &[&str]) -> Result<(), String> {
    for name in fields.keys() {
        if !keys.contains(&name.as_str()) && !name.starts_with("x-") {
            return Err(format!("unsupported field {name:?}"));
        }
    }
    Ok(())
}

pub(crate) fn identifier(name: &str) -> Result<(), String> {
    if !(1..=64).contains(&name.len())
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return Err(format!("unsupported name {name:?}"));
    }
    Ok(())
}

#[derive(Clone, Serialize, serde::Deserialize)]
pub(crate) struct Warning {
    location: String,
    code: String,
}

#[derive(Default)]
pub(crate) struct Findings {
    pub warnings: Vec<Warning>,
    steps: usize,
}

impl Findings {
    pub fn add(&mut self, location: &str, code: &'static str) {
        if self.warnings.len() < MAX_WARNINGS {
            self.warnings.push(Warning {
                location: location.into(),
                code: code.into(),
            });
        }
    }

    fn exhausted(&self) -> bool {
        self.warnings.len() >= MAX_WARNINGS || self.steps > MAX_STEPS
    }

    fn visit(&mut self, path: &str) -> bool {
        if self.exhausted() {
            return false;
        }
        self.steps += 1;
        if self.steps > MAX_STEPS {
            self.add(path, "validation_limit");
            return false;
        }
        true
    }
}

pub(crate) struct Compiler<'a> {
    root: &'a Value,
    nullable: bool,
    remaining: usize,
    reference_bytes: usize,
}

pub(crate) struct Schema {
    kind: Kind,
    nullable: bool,
    choices: Vec<Value>,
}

enum Kind {
    Object {
        properties: BTreeMap<String, Schema>,
        required: BTreeSet<String>,
        additional: bool,
    },
    Array {
        items: Box<Schema>,
        bounds: Bounds,
    },
    String(Bounds),
    Integer(Bounds),
    Number(Bounds),
    Boolean,
}

struct Bounds {
    min: f64,
    max: f64,
}

impl Bounds {
    fn parse(fields: &Object, low: &str, high: &str) -> Result<Self, String> {
        let read = |k: &str, default| -> Result<f64, String> {
            let Some(v) = fields.get(k) else {
                return Ok(default);
            };
            if low != "minimum" && !v.is_u64() {
                return Err(format!("invalid {k}"));
            }
            v.as_f64()
                .filter(|n| n.abs() <= 9_007_199_254_740_991.0)
                .ok_or_else(|| format!("invalid {k}"))
        };
        let min = read(low, f64::NEG_INFINITY)?;
        let max = read(high, f64::INFINITY)?;
        if min > max {
            return Err(format!("{low} exceeds {high}"));
        }
        Ok(Self { min, max })
    }

    fn check(&self, value: f64, path: &str, out: &mut Findings) {
        if value < self.min {
            out.add(path, "minimum");
        }
        if value > self.max {
            out.add(path, "maximum");
        }
    }
}

impl<'a> Compiler<'a> {
    pub fn new(root: &'a Value, nullable: bool) -> Self {
        Self {
            root,
            nullable,
            remaining: 2048,
            reference_bytes: 4 * crate::MAX_BYTES,
        }
    }

    pub fn resolve(&mut self, value: &'a Value, section: &str) -> Result<&'a Value, String> {
        let Some(reference) = value.get("$ref") else {
            return Ok(value);
        };
        if object(value)?.len() != 1 {
            return Err("siblings of $ref are unsupported".into());
        }
        let name = reference
            .as_str()
            .and_then(|r| r.strip_prefix(&format!("#/components/{section}/")))
            .ok_or("only direct local component references are supported")?;
        identifier(name)?;
        let target = self
            .root
            .get("components")
            .and_then(|c| c.get(section))
            .and_then(|s| s.get(name))
            .ok_or_else(|| format!("unresolved $ref in {section}: {name}"))?;
        let size = serde_json::to_vec(target).map_err(|e| e.to_string())?.len();
        self.reference_bytes = self
            .reference_bytes
            .checked_sub(size)
            .ok_or("reference expansion exceeds 4 MiB")?;
        if target.get("$ref").is_some() {
            return Err("chained component references are unsupported".into());
        }
        Ok(target)
    }

    pub fn compile(&mut self, raw: &'a Value, depth: usize) -> Result<Schema, String> {
        if depth > 16 || self.remaining == 0 {
            return Err("schema exceeds depth 16 or 2048 nodes (possible cycle)".into());
        }
        self.remaining -= 1;
        let fields = object(self.resolve(raw, "schemas")?)?;
        let mut keys = vec![
            "type",
            "description",
            "title",
            "example",
            "default",
            "enum",
            "deprecated",
        ];
        if self.nullable {
            keys.push("nullable");
        } else {
            keys.push("examples");
        }
        let kind = match string(fields, "type")? {
            "object" => {
                keys.extend(["properties", "required", "additionalProperties"]);
                let mut properties = BTreeMap::new();
                if let Some(raw) = fields.get("properties") {
                    for (key, schema) in object(raw)? {
                        identifier(key)?;
                        properties.insert(
                            key.clone(),
                            self.compile(schema, depth + 1)
                                .map_err(|e| format!("{key}: {e}"))?,
                        );
                    }
                }
                let mut required = BTreeSet::new();
                if let Some(names) = fields.get("required") {
                    for name in names.as_array().ok_or("expected required array")? {
                        let name = name.as_str().ok_or("expected required property name")?;
                        if !properties.contains_key(name) || !required.insert(name.to_owned()) {
                            return Err(format!("unknown or duplicate required property {name:?}"));
                        }
                    }
                }
                Kind::Object {
                    properties,
                    required,
                    additional: boolean(fields, "additionalProperties", true)?,
                }
            }
            "array" => {
                keys.extend(["items", "minItems", "maxItems"]);
                Kind::Array {
                    items: Box::new(self.compile(
                        fields.get("items").ok_or("array requires items")?,
                        depth + 1,
                    )?),
                    bounds: Bounds::parse(fields, "minItems", "maxItems")?,
                }
            }
            "string" => {
                keys.extend(["minLength", "maxLength"]);
                Kind::String(Bounds::parse(fields, "minLength", "maxLength")?)
            }
            t @ ("integer" | "number") => {
                keys.extend(["minimum", "maximum"]);
                let bounds = Bounds::parse(fields, "minimum", "maximum")?;
                if t == "integer" {
                    Kind::Integer(bounds)
                } else {
                    Kind::Number(bounds)
                }
            }
            "boolean" => Kind::Boolean,
            other => return Err(format!("unsupported schema type {other:?}")),
        };
        supported(fields, &keys)?;
        let nullable = boolean(fields, "nullable", false)?;
        let mut schema = Schema {
            kind,
            nullable,
            choices: Vec::new(),
        };
        if let Some(values) = fields.get("enum") {
            let choices = values
                .as_array()
                .filter(|v| (1..=64).contains(&v.len()))
                .ok_or("enum requires 1–64 scalar choices")?;
            for choice in choices {
                let mut result = Findings::default();
                schema.check(choice, "enum", &mut result);
                if choice.is_array() || choice.is_object() || !result.warnings.is_empty() {
                    return Err("invalid enum value for schema".into());
                }
            }
            schema.choices = choices.clone();
        }
        Ok(schema)
    }
}

impl Schema {
    pub fn scalar(&self) -> bool {
        !matches!(self.kind, Kind::Object { .. } | Kind::Array { .. })
    }

    pub fn parameter(&self, text: &str, path: &str, out: &mut Findings) {
        let value = match self.kind {
            Kind::String(_) => Value::String(text.into()),
            _ => match serde_json::from_str::<Value>(text) {
                Ok(value) if value.is_boolean() || value.is_number() => value,
                _ => return out.add(path, "type"),
            },
        };
        self.check(&value, path, out);
    }

    pub fn check(&self, v: &Value, path: &str, out: &mut Findings) {
        if !out.visit(path) {
            return;
        }
        match (&self.kind, v) {
            (_, Value::Null) if self.nullable => {}
            (Kind::Boolean, Value::Bool(_)) => {}
            (Kind::String(b), Value::String(s)) => b.check(s.chars().count() as f64, path, out),
            (Kind::Number(b) | Kind::Integer(b), Value::Number(n)) => {
                let Some(number) = n.as_f64() else {
                    return out.add(path, "type");
                };
                if matches!(self.kind, Kind::Integer(_)) && number.fract() != 0.0 {
                    return out.add(path, "type");
                }
                b.check(number, path, out);
            }
            (
                Kind::Object {
                    properties,
                    required,
                    additional,
                },
                Value::Object(fields),
            ) => {
                for (key, schema) in properties {
                    if !out.visit(path) {
                        return;
                    }
                    let child = format!("{path}.{key}");
                    if let Some(value) = fields.get(key) {
                        schema.check(value, &child, out);
                    } else if required.contains(key) {
                        out.add(&child, "required");
                    }
                }
                if !additional && fields.keys().any(|key| !properties.contains_key(key)) {
                    out.add(path, "additional_property");
                }
            }
            (Kind::Array { items, bounds }, Value::Array(values)) => {
                bounds.check(values.len() as f64, path, out);
                for (index, value) in values.iter().enumerate() {
                    if out.exhausted() {
                        return;
                    }
                    items.check(value, &format!("{path}[{index}]"), out);
                }
            }
            _ => return out.add(path, "type"),
        }
        if !self.choices.is_empty()
            && !self.choices.iter().any(|choice| {
                if choice == v {
                    return true;
                }
                // Numeric enum members compare by value. Avoid rounding distinct large integers together.
                matches!((choice,v),(Value::Number(a),Value::Number(b))
                if (a.is_f64() || b.is_f64()) && a.as_f64()==b.as_f64()
                    && a.as_f64().is_some_and(|n|n.abs()<=9_007_199_254_740_991.0))
            })
        {
            out.add(path, "enum");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nested_fields_and_arrays_have_bounded_deterministic_locations() {
        let raw = json!({"type":"array","minItems":1,"items":{"type":"object","properties":{
            "label":{"type":"string","maxLength":1,"nullable":true},
            "flag":{"type":"boolean"},
            "size":{"type":"number","enum":[1,2.5]}
        },"required":["label"]}});
        let schema = Compiler::new(&raw, true).compile(&raw, 1).unwrap();
        let check = |v: &Value| {
            let mut out = Findings::default();
            schema.check(v, "body", &mut out);
            out.warnings
        };
        assert!(
            check(&json!([{"label":"é","flag":true,"size":1.0},{"label":null,"size":2.5}]))
                .is_empty()
        );
        assert_eq!(check(&json!([]))[0].code, "minimum");
        let bad = check(&json!([{"label":"long","flag":0},{"size":3}]));
        assert_eq!(
            bad.iter()
                .map(|w| (w.location.as_str(), w.code.as_str()))
                .collect::<Vec<_>>(),
            [
                ("body[0].flag", "type"),
                ("body[0].label", "maximum"),
                ("body[1].label", "required"),
                ("body[1].size", "enum")
            ]
        );
        assert_eq!(check(&Value::Array(vec![Value::Null; 17])).len(), 16);
        let big = Value::Array(vec![json!({"label":null}); 17_000]);
        assert_eq!(check(&big)[0].code, "validation_limit");
    }
}
