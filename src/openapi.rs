//! OpenAPI import and request contracts share the same operation compiler.
use crate::{
    config::{check_name, parse, valid_path},
    engine::Conditions,
    schema::{Compiler, Findings, Object, Schema, boolean, identifier, object, string, supported},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct Contract {
    operations: Vec<Operation>,
    pub strict: bool,
}

struct Operation {
    path: String,
    method: String,
    parameters: Vec<Parameter>,
    body: Option<Body>,
    rule: String,
    response: Value,
}

struct Body {
    required: bool,
    schema: Option<Schema>,
}

struct Parameter {
    location: Location,
    name: String,
    required: bool,
    schema: Schema,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Location {
    Path,
    Query,
    Header,
}

fn route_path(raw: &str) -> Result<(String, Option<&str>), String> {
    if raw.len() > 512 {
        return Err("path exceeds 512 bytes".into());
    }
    if valid_path(raw) {
        return Ok((raw.into(), None));
    }
    if let Some((base, last)) = raw.rsplit_once('/')
        && let Some(name) = last.strip_prefix('{').and_then(|s| s.strip_suffix('}'))
        && (base.is_empty() || (base != "/" && valid_path(base)))
    {
        identifier(name)?;
        return Ok((format!("{base}/{{id}}"), Some(name)));
    }
    Err(format!(
        "unsupported path {raw:?}, use one final path variable at most"
    ))
}

fn parameters<'a>(
    compiler: &mut Compiler<'a>,
    item: &'a Object,
    op: &'a Object,
    capture: Option<&str>,
) -> Result<Vec<Parameter>, String> {
    let mut params = BTreeMap::new();
    for level in [item, op] {
        let Some(list) = level.get("parameters") else {
            continue;
        };
        let mut seen = BTreeSet::new();
        for raw in list.as_array().ok_or("parameters requires a list")? {
            let fields = object(compiler.resolve(raw, "parameters")?)?;
            supported(
                fields,
                &[
                    "in",
                    "name",
                    "required",
                    "schema",
                    "description",
                    "example",
                    "examples",
                    "deprecated",
                ],
            )?;
            let mut name = string(fields, "name")?.to_owned();
            identifier(&name)?;
            let required = boolean(fields, "required", false)?;
            let location = match string(fields, "in")? {
                "path" => {
                    if Some(name.as_str()) != capture || !required {
                        return Err("path parameter must match the template and be required".into());
                    }
                    Location::Path
                }
                "query" => Location::Query,
                "header" => {
                    name.make_ascii_lowercase();
                    if matches!(name.as_str(), "accept" | "content-type" | "authorization") {
                        return Err("reserved OpenAPI header parameter".into());
                    }
                    Location::Header
                }
                _ => return Err("only path, query and header parameters are supported".into()),
            };
            let key = (location, name.clone());
            if !seen.insert(key.clone()) {
                return Err(format!("duplicate parameter {name}"));
            }
            let schema =
                compiler.compile(fields.get("schema").ok_or("parameter requires schema")?, 1)?;
            if !schema.scalar() {
                return Err("parameters require scalar schemas".into());
            }
            params.insert(
                key,
                Parameter {
                    location,
                    name,
                    required,
                    schema,
                },
            );
        }
    }
    if capture.is_some() && !params.values().any(|p| p.location == Location::Path) {
        return Err("missing required path parameter".into());
    }
    if params.len() > 64 {
        return Err("more than 64 parameters".into());
    }
    Ok(params.into_values().collect())
}

fn request_body<'a>(compiler: &mut Compiler<'a>, raw: &'a Value) -> Result<Body, String> {
    let fields = object(compiler.resolve(raw, "requestBodies")?)?;
    supported(fields, &["description", "required", "content"])?;
    let content = object(
        fields
            .get("content")
            .ok_or("requestBody requires content")?,
    )?;
    if content.len() != 1 || !content.contains_key("application/json") {
        return Err("only application/json request content is supported".into());
    }
    let media = object(&content["application/json"])?;
    supported(media, &["schema", "example", "examples"])?;
    let schema = media
        .get("schema")
        .map(|v| compiler.compile(v, 1))
        .transpose()?;
    Ok(Body {
        required: boolean(fields, "required", false)?,
        schema,
    })
}

fn response_example<'a>(compiler: &mut Compiler<'a>, raw: &'a Value) -> Result<Value, String> {
    let responses = object(raw)?;
    if responses.is_empty() {
        return Err("responses cannot be empty".into());
    }
    let mut choice = None;
    for (key, value) in responses {
        if key.starts_with("x-") {
            continue;
        }
        let status = match key.as_str() {
            "default" => 501,
            _ => key
                .parse::<u16>()
                .ok()
                .filter(|n| (200..=599).contains(n) && n.to_string() == *key)
                .ok_or("use explicit response status codes or default")?,
        };
        let response = object(compiler.resolve(value, "responses")?)?;
        string(response, "description")?;
        let rank = (key == "default", status);
        if choice.as_ref().is_none_or(|(best, _)| rank < *best) {
            choice = Some((rank, response));
        }
    }
    let Some(((_, status), response)) = choice else {
        return Err("no response status".into());
    };
    let mut result = json!({"status":status});
    if matches!(status, 204 | 205 | 304) {
        return Ok(result);
    }
    let Some(media) = response
        .get("content")
        .map(object)
        .transpose()?
        .and_then(|c| c.get("application/json"))
    else {
        return Ok(result);
    };
    let fields = object(media)?;
    let example = if let Some(value) = fields.get("example") {
        Some(value)
    } else if let Some(examples) = fields.get("examples") {
        let named = object(examples)?.values().next().ok_or("empty examples")?;
        Some(
            compiler
                .resolve(named, "examples")?
                .get("value")
                .ok_or("named example requires inline value")?,
        )
    } else if let Some(schema) = fields.get("schema") {
        let schema = compiler.resolve(schema, "schemas")?;
        schema
            .get("example")
            .or_else(|| schema.get("examples").and_then(|values| values.get(0)))
    } else {
        None
    };
    if let Some(value) = example {
        if value.to_string().contains("${") {
            return Err("response example contains reserved template syntax".into());
        }
        result["json"] = value.clone();
    }
    Ok(result)
}

impl Contract {
    pub fn compile(root: &Value, strict: bool) -> Result<Self, String> {
        let fields = object(root)?;
        let version = string(fields, "openapi")?;
        let Some((line, patch)) = version.rsplit_once('.') else {
            return Err("invalid OpenAPI version".into());
        };
        if !matches!(line, "3.0" | "3.1")
            || patch.is_empty()
            || !patch.bytes().all(|c| c.is_ascii_digit())
        {
            return Err("expected OpenAPI 3.0.x or 3.1.x".into());
        }
        let info = object(&root["info"])?;
        string(info, "title")?;
        string(info, "version")?;
        if fields.contains_key("jsonSchemaDialect") || fields.contains_key("webhooks") {
            return Err("custom schema dialects and OpenAPI webhooks are unsupported".into());
        }
        let mut compiler = Compiler::new(root, line == "3.0");
        let mut operations: Vec<Operation> = Vec::new();
        let mut ids = BTreeSet::new();
        let mut templates = BTreeSet::new();
        for (raw, path_item) in object(&root["paths"])? {
            if raw.starts_with("x-") {
                continue;
            }
            let (path, capture) = route_path(raw)?;
            if !templates.insert(path.clone()) {
                return Err(format!("ambiguous path {raw}"));
            }
            let item = object(path_item)?;
            for (method, value) in item {
                match method.as_str() {
                    "description" | "summary" | "parameters" | "servers" => continue,
                    "get" | "post" | "put" | "patch" | "delete" => {}
                    key if key.starts_with("x-") => continue,
                    _ => return Err(format!("{raw}: unsupported path field {method}")),
                }
                if operations.len() >= 128 {
                    return Err("contract exceeds 128 operations".into());
                }
                if operations.iter().any(|o| {
                    o.method.eq_ignore_ascii_case(method) && crate::engine::overlap(&o.path, &path)
                }) {
                    return Err(format!("{method} {raw}: ambiguous path"));
                }
                let op = object(value)?;
                let label = format!("{method} {raw}");
                supported(
                    op,
                    &[
                        "operationId",
                        "description",
                        "tags",
                        "summary",
                        "externalDocs",
                        "parameters",
                        "requestBody",
                        "responses",
                        "deprecated",
                        "servers",
                        "security",
                    ],
                )
                .map_err(|e| format!("{label}: {e}"))?;
                let mut rule = format!("operation-{}", operations.len() + 1);
                if op.contains_key("operationId") {
                    let id = string(op, "operationId")?;
                    if !ids.insert(id) {
                        return Err(format!("duplicate operationId {id:?}"));
                    }
                    if check_name(id).is_ok() {
                        rule = id.into();
                    }
                }
                let parameters = parameters(&mut compiler, item, op, capture)
                    .map_err(|e| format!("{label} parameters: {e}"))?;
                let body = op
                    .get("requestBody")
                    .map(|v| request_body(&mut compiler, v))
                    .transpose()
                    .map_err(|e| format!("{label} requestBody: {e}"))?;
                let response = response_example(
                    &mut compiler,
                    op.get("responses")
                        .ok_or_else(|| format!("{label} requires responses"))?,
                )
                .map_err(|e| format!("{label} responses: {e}"))?;
                operations.push(Operation {
                    path: path.clone(),
                    method: method.to_ascii_uppercase(),
                    parameters,
                    body,
                    rule,
                    response,
                });
            }
        }
        if operations.is_empty() {
            return Err("contract has no supported operations".into());
        }
        Ok(Self { operations, strict })
    }

    pub fn check(&self, request: Request<'_>) -> Findings {
        let mut out = Findings::default();
        let Some(op) = self
            .operations
            .iter()
            .find(|o| o.method == request.method && o.path == request.pattern)
        else {
            out.add("route", "undocumented_operation");
            return out;
        };
        let fields = request.fields;
        for param in &op.parameters {
            let name = &param.name;
            let (location, value, duplicate) = match param.location {
                Location::Path => ("path", request.key, false),
                Location::Header => (
                    "header",
                    fields.headers.get(name).map(String::as_str),
                    request.invalid_headers.contains(name),
                ),
                Location::Query => (
                    "query",
                    fields.query.get(name).map(String::as_str),
                    request.duplicate_query.contains(name),
                ),
            };
            let path = format!("{location}.{name}");
            if duplicate {
                out.add(&path, "invalid_parameter");
            } else if let Some(text) = value {
                param.schema.parameter(text, &path, &mut out);
            } else if param.required {
                out.add(&path, "required");
            }
        }
        match (&op.body, request.has_body) {
            (None, true) => out.add("body", "unexpected_body"),
            (Some(body), false) if body.required => out.add("body", "required"),
            (Some(body), true) => {
                if !fields.headers.get("content-type").is_some_and(|v| {
                    v.split(';')
                        .next()
                        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
                }) {
                    out.add("header.content-type", "media_type");
                }
                match &fields.json {
                    None => out.add("body", "invalid_json"),
                    Some(v) => {
                        if let Some(schema) = &body.schema {
                            schema.check(v, "body", &mut out);
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }
}

pub(crate) struct Request<'a> {
    pub method: &'a str,
    pub pattern: &'a str,
    pub key: Option<&'a str>,
    pub fields: &'a Conditions,
    pub has_body: bool,
    pub invalid_headers: &'a BTreeSet<String>,
    pub duplicate_query: &'a BTreeSet<String>,
}

/// Build a self-contained, editable managed scenario. The CLI owns file creation.
pub fn import_openapi(text: &str) -> Result<String, String> {
    let source = parse(text)?;
    let contract = Contract::compile(&source, false)?;
    let routes: Vec<_> = contract
        .operations
        .into_iter()
        .map(|op| {
            json!({
                "method":op.method,"path":op.path,
                "rules":[{"name":op.rule,"actions":[{"respond":op.response}]}]
            })
        })
        .collect();
    let scenario = json!({"name":"imported","schema_version":2,"initial_data":{},"routes":routes,"contract":source});
    let mut buffer = vec![0; crate::MAX_BYTES];
    let mut writer = std::io::Cursor::new(buffer.as_mut_slice());
    serde_json::to_writer_pretty(&mut writer, &scenario)
        .map_err(|_| "generated scenario exceeds 1 MiB")?;
    let size = writer.position() as usize;
    buffer.truncate(size);
    let output = String::from_utf8(buffer).map_err(|e| e.to_string())?;
    crate::load(&output).map_err(|e| format!("generated scenario: {e}"))?;
    Ok(output)
}
