use crate::{
    MAX_BYTES, Scenario,
    actions::{Failure, Records},
    catalog::{Catalog, Policy},
    engine::{Conditions, Decision, Fields, Miss, Reply},
    instances::{Registry, Retention},
    storage::Store,
};
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use percent_encoding::percent_decode_str;
use std::{collections::BTreeSet, error::Error, sync::Arc};

use crate::{instances::timestamp, openapi, schema::Warning, workflow::Control};
use serde::Serialize;

use crate::access::{Role, Shared, User};
pub struct Workspace(Runtime);

pub struct WorkspaceOptions {
    pub shared: Option<String>,
    pub database: Option<std::path::PathBuf>,
    pub database_limit_mib: u32,
    pub history_limit: u32,
    pub history_ttl_seconds: Option<u32>,
    pub dashboard: bool,
    pub catalog: bool,
    pub catalog_webhooks: bool,
}

impl Workspace {
    /// Dispatch offline plans through the production request path without a listener.
    pub(crate) async fn replay(
        &self,
        method: &str,
        path: &str,
        payload: &str,
    ) -> Result<(u16, Option<serde_json::Value>), String> {
        let mut builder = Request::builder().method(method).uri(path);
        if !payload.is_empty() {
            builder = builder.header(header::CONTENT_TYPE, "application/json")
        }
        let request = builder
            .body(Body::from(payload.to_owned()))
            .map_err(|e| e.to_string())?;
        let response = serve(&self.0, request).await.unwrap_or_else(failure);
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), MAX_BYTES)
            .await
            .map_err(|_| "unreadable response")?;
        let value = if bytes.is_empty() {
            None
        } else {
            Some(serde_json::from_slice(&bytes).map_err(|_| "expected JSON response")?)
        };
        Ok((status, value))
    }

    pub fn open(
        text: &str,
        external: Option<&str>,
        strict: bool,
        options: WorkspaceOptions,
    ) -> Result<Self, String> {
        Self::open_with_transforms(text, external, strict, options, Default::default())
    }

    /// Check approvals for both the startup scenario and recovered revisions.
    pub fn open_with_transforms(
        text: &str,
        external: Option<&str>,
        strict: bool,
        options: WorkspaceOptions,
        transforms: crate::TransformPolicy,
    ) -> Result<Self, String> {
        Self::prepare(text, external, strict, options, false, transforms)
    }

    /// Validate inputs with the startup policy. Never open or initialize a workspace file.
    pub fn validate(
        text: &str,
        external: Option<&str>,
        strict: bool,
        options: WorkspaceOptions,
        metrics: bool,
    ) -> Result<Vec<String>, String> {
        Self::validate_with_transforms(text, external, strict, options, metrics, Default::default())
    }

    /// Validate with explicit approvals, without opening a database.
    pub fn validate_with_transforms(
        text: &str,
        external: Option<&str>,
        strict: bool,
        options: WorkspaceOptions,
        metrics: bool,
        transforms: crate::TransformPolicy,
    ) -> Result<Vec<String>, String> {
        let workspace = Self::prepare(text, external, strict, options, true, transforms)?
            .with_diagnostics(metrics, false)?;
        Ok(workspace.warnings().to_vec())
    }

    /// Enable aggregate metrics and/or best-effort JSON logs before serving.
    pub fn with_diagnostics(mut self, metrics: bool, json: bool) -> Result<Self, String> {
        if metrics && self.0.scenario.initial.is_none() {
            return Err("--metrics requires schema 2, 3, 4 or 5".into());
        }
        self.0.instances.diagnostics =
            Arc::new(crate::diagnostics::Diagnostics::new(metrics, json)?);
        Ok(self)
    }

    fn prepare(
        text: &str,
        external: Option<&str>,
        strict: bool,
        options: WorkspaceOptions,
        offline: bool,
        transforms: crate::TransformPolicy,
    ) -> Result<Self, String> {
        let scenario = crate::config::load_approved(text, external, strict, &transforms)?;
        if scenario.initial.is_none() {
            if options.dashboard {
                return Err("--dashboard requires schema 2, 3, 4 or 5".into());
            }
            if options.shared.is_some()
                || options.database.is_some()
                || options.catalog
                || options.catalog_webhooks
                || options.history_ttl_seconds.is_some()
                || options.history_limit != 256
            {
                return Err("workspace options require schema 2, 3, 4 or 5".into());
            }
        }
        if !(1..=1024).contains(&options.history_limit)
            || options.history_ttl_seconds == Some(0)
            || !(1..=4096).contains(&options.database_limit_mib)
        {
            return Err("invalid workspace limits".into());
        }
        let retention = Retention {
            count: options.history_limit as usize,
            ttl_ms: options.history_ttl_seconds.map(|n| u64::from(n) * 1000),
        };
        let shared = options.shared.as_deref().map(Shared::load).transpose()?;
        let policy = Policy {
            transforms,
            destinations: shared.as_ref().map(|s| s.destinations.clone()),
            strict,
            webhooks: options.catalog_webhooks,
            database: options.database.is_some(),
        };
        policy.check(&scenario)?;
        let (mut instances, catalog) = if let Some(path) = options.database.filter(|_| !offline) {
            let identity = if shared.is_some() {
                serde_json::to_string(&("shared-v1", text, external, strict))
            } else {
                serde_json::to_string(&(text, external, strict))
            }
            .map_err(|e| e.to_string())?;
            let (store, state) = Store::open(&path, &identity, options.database_limit_mib)?;
            Registry::recover(&scenario, Arc::new(store), retention, policy.clone(), state)?
        } else {
            (Registry::memory(retention), Catalog::default())
        };
        instances.destinations = policy.destinations.clone();
        Ok(Self(Runtime {
            shared,
            scenario,
            instances,
            catalog,
            policy,
            enable_catalog: options.dashboard || options.catalog || options.catalog_webhooks,
            dashboard: options.dashboard,
            delays: tokio::sync::Semaphore::new(MAX_DELAYS),
            design_slots: Arc::new(tokio::sync::Semaphore::new(2)),
        }))
    }

    pub fn warnings(&self) -> &[String] {
        self.0.scenario.warnings()
    }

    /// Call after binding, inside the Tokio runtime.
    pub fn into_router(self) -> Result<Router, String> {
        self.router(None)
    }
    pub fn into_router_with_amqp(
        self,
        listener: tokio::net::TcpListener,
        password: Option<String>,
    ) -> Result<Router, String> {
        if !listener
            .local_addr()
            .map_err(|e| e.to_string())?
            .ip()
            .is_loopback()
        {
            return Err("AMQP requires a loopback listener".into());
        }
        if self.0.shared.is_none()
            && !password
                .as_ref()
                .is_some_and(|p| (16..=128).contains(&p.len()) && !p.contains('\0'))
        {
            return Err("supply a 16–128 byte BIS_AMQP_PASSWORD".into());
        }
        self.router(Some((listener, password)))
    }
    fn router(
        self,
        amqp: Option<(tokio::net::TcpListener, Option<String>)>,
    ) -> Result<Router, String> {
        let runtime = Arc::new(self.0);
        if runtime.shared.is_some() {
            runtime
                .instances
                .expire()
                .map_err(|_| "cannot expire instances")?;
            let weak = Arc::downgrade(&runtime);
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    let Some(runtime) = weak.upgrade() else { break };
                    if runtime.instances.expire().is_err() {
                        eprintln!("bis: instance expiration failed");
                    }
                }
            });
        }
        runtime.instances.resume()?;
        let router = Router::new().fallback(dispatch).with_state(runtime.clone());
        if let Some((listener, password)) = amqp {
            let (stop, cancelled) = tokio::sync::watch::channel(());
            tokio::spawn(crate::amqp::listen(
                listener,
                Arc::downgrade(&runtime),
                password,
                cancelled,
            ));
            // The final router drop stops accepts and all sessions, including idle clients.
            return Ok(router.layer(axum::Extension(stop)));
        }
        Ok(router)
    }
}

const MAX_DELAYS: usize = 64;

pub(crate) struct Runtime {
    pub(crate) shared: Option<Shared>,
    delays: tokio::sync::Semaphore,
    catalog: Catalog,
    policy: Policy,
    enable_catalog: bool,
    scenario: Scenario,
    pub(crate) instances: Registry,
    dashboard: bool,
    design_slots: Arc<tokio::sync::Semaphore>,
}

pub fn app(scenario: Scenario) -> Router {
    router(scenario, false)
}

/// Enable local inspection of all stored records. Use only with trusted clients.
pub fn dashboard_app(scenario: Scenario) -> Result<Router, String> {
    if scenario.initial.is_none() {
        return Err("--dashboard requires schema 2, 3, 4 or 5".into());
    }
    Ok(router(scenario, true))
}

fn router(scenario: Scenario, dashboard: bool) -> Router {
    Router::new()
        .fallback(dispatch)
        .with_state(Arc::new(Runtime {
            shared: None,
            instances: Registry::default(),
            catalog: Catalog::default(),
            policy: Policy {
                transforms: Default::default(),
                strict: scenario.contract.as_ref().is_some_and(|c| c.strict),
                webhooks: false,
                database: false,
                destinations: None,
            },
            enable_catalog: dashboard,
            scenario,
            dashboard,
            delays: tokio::sync::Semaphore::new(MAX_DELAYS),
            design_slots: Arc::new(tokio::sync::Semaphore::new(2)),
        }))
}

fn decode(s: &str) -> Result<String, ()> {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'%'
            && !(bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit))
        {
            return Err(());
        }
    }
    percent_decode_str(&s.replace('+', " "))
        .decode_utf8()
        .map(|s| s.into_owned())
        .map_err(|_| ())
}

fn query_fields(raw: &str) -> Result<(Fields, BTreeSet<String>), ()> {
    let mut fields = Fields::new();
    let mut duplicates = BTreeSet::new();
    for pair in raw.split('&').filter(|s| !s.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode(key)?;
        if fields.insert(key.clone(), decode(value)?).is_some() {
            duplicates.insert(key);
        }
    }
    for key in &duplicates {
        fields.remove(key);
    }
    Ok((fields, duplicates))
}

fn header_fields(headers: &HeaderMap) -> Fields {
    headers
        .keys()
        .filter_map(|key| {
            let mut values = headers.get_all(key).iter();
            let value = values.next()?.to_str().ok()?;
            values
                .next()
                .is_none()
                .then(|| (key.to_string(), value.to_string()))
        })
        .collect()
}

#[derive(Clone)]
struct ErrorReason(&'static str);

fn error(status: StatusCode, code: &'static str) -> Response {
    (
        status,
        axum::Extension(ErrorReason(code)),
        [(header::CONTENT_TYPE, "application/json")],
        format!(r#"{{"error":"{code}"}}"#),
    )
        .into_response()
}

// A failed HTTP/1 body prevents a complete response. Header visibility is transport dependent.
struct AbortBody;
impl http_body::Body for AbortBody {
    type Data = axum::body::Bytes;
    type Error = std::io::Error;
    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        std::task::Poll::Ready(Some(Err(std::io::Error::other("simulated disconnect"))))
    }
}

async fn reply(response: Reply) -> Response {
    if response.delay_ms > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(response.delay_ms.into())).await;
    }
    // All status codes were range-checked before binding.
    let Ok(status) = StatusCode::from_u16(response.status) else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "invalid_status");
    };
    match response.fault {
        Some(crate::engine::Fault::Disconnect) => {
            return (
                status,
                [(header::CONNECTION, "close")],
                Body::new(AbortBody),
            )
                .into_response();
        }
        Some(crate::engine::Fault::MalformedJson) => {
            return (status, [(header::CONTENT_TYPE, "application/json")], "{").into_response();
        }
        None => {}
    }
    match response.json {
        Some(json) => (status, [(header::CONTENT_TYPE, "application/json")], json).into_response(),
        None => (status, Body::empty()).into_response(),
    }
}

fn failure(Failure(status, code): Failure) -> Response {
    error(
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        code,
    )
}

fn json(status: StatusCode, data: impl Serialize) -> Result<Response, Failure> {
    let bytes = serde_json::to_vec(&data).map_err(|_| Failure(500, "serialization_failed"))?;
    Ok((status, [(header::CONTENT_TYPE, "application/json")], bytes).into_response())
}

fn wrong_method(allow: &str) -> Response {
    (
        [(header::ALLOW, allow.to_owned())],
        error(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"),
    )
        .into_response()
}

fn parse_id(text: &str) -> Result<u64, Failure> {
    text.parse::<u64>()
        .ok()
        .filter(|n| *n > 0 && n.to_string() == text)
        .ok_or(Failure(404, "instance_not_found"))
}

fn admin(
    runtime: &Runtime,
    principal: Option<(&Shared, &User)>,
    path: &str,
    method: &str,
    body: &[u8],
) -> Result<Response, Failure> {
    let registry = &runtime.instances;
    let seed = runtime
        .scenario
        .initial
        .as_ref()
        .ok_or(Failure(404, "route_not_found"))?;
    let mut parts = path.split('/');
    let resource = (parts.next(), parts.next(), parts.next());
    if parts.next().is_some() {
        return Err(Failure(404, "route_not_found"));
    }
    let ok = StatusCode::OK;
    if path == "metrics" && registry.diagnostics.metrics {
        if method != "GET" {
            return Ok(wrong_method("GET"));
        }
        if !body.is_empty() {
            return Err(Failure(400, "unexpected_body"));
        }
        return Ok((
            [
                (
                    header::CONTENT_TYPE,
                    "text/plain; version=0.0.4; charset=utf-8",
                ),
                (header::CACHE_CONTROL, "no-store"),
            ],
            registry.metrics()?,
        )
            .into_response());
    }
    if let Some((shared, user)) = principal {
        match (resource, method) {
            ((Some("session"), None, None), "GET") if body.is_empty() => {
                return json(ok, shared.session(user));
            }
            ((Some("audit"), None, None), "GET") if body.is_empty() => {
                return json(ok, shared.audit()?);
            }
            ((Some("instances"), Some(id), Some("access")), "PUT") => {
                let grant =
                    serde_json::from_slice(body).map_err(|_| Failure(400, "invalid_readers"))?;
                shared.validate(&grant)?;
                return json(ok, registry.share(parse_id(id)?, grant)?);
            }
            ((Some("instances"), Some(id), Some("redeliver")), "POST") if body.is_empty() => {
                registry.redeliver(parse_id(id)?)?;
                return Ok(StatusCode::ACCEPTED.into_response());
            }
            _ => (),
        }
    } else if path == "session" && method == "GET" && body.is_empty() {
        return json(ok, serde_json::json!({"shared":false}));
    }
    if let (Some("instances"), Some(id), Some("verify-messages")) = resource {
        if method != "POST" {
            return Ok(wrong_method("POST"));
        }
        let input: crate::messaging::Expectation = serde_json::from_slice(body)
            .map_err(|_| Failure(400, "invalid_message_expectation"))?;
        return json(ok, input.check(&registry.messages(parse_id(id)?, None)?)?);
    }
    if let (Some("instances"), Some(id), Some("messages")) = resource {
        let control = match method {
            "GET" if body.is_empty() => None,
            "POST" => Some(
                serde_json::from_slice(body)
                    .map_err(|_| Failure(400, "invalid_message_control"))?,
            ),
            "GET" => return Err(Failure(400, "unexpected_body")),
            _ => return Ok(wrong_method("GET, POST")),
        };
        return Ok((
            [(header::CACHE_CONTROL, "no-store")],
            json(ok, registry.messages(parse_id(id)?, control)?)?,
        )
            .into_response());
    }
    if let (Some("instances"), Some(id), Some("verify")) = resource {
        if method != "POST" {
            return Ok(wrong_method("POST"));
        }
        return json(ok, registry.verify(parse_id(id)?, body)?);
    }
    if !body.is_empty() && !(resource == (Some("instances"), None, None) && method == "POST") {
        return Err(Failure(400, "unexpected_body"));
    }
    match (resource, method) {
        ((Some("workspace"), None, None), _) if runtime.enable_catalog => {
            if method != "GET" {
                return Ok(wrong_method("GET"));
            }
            json(
                ok,
                serde_json::json!({"startup":runtime.scenario.name,"persistent":registry.persistent()}),
            )
        }
        ((Some("instances"), None, None), "POST") => {
            if principal.is_some() {
                registry.expire()?;
            }
            if !body.is_empty() {
                let input: serde_json::Value =
                    serde_json::from_slice(body).map_err(|_| Failure(400, "invalid_json"))?;
                if runtime.enable_catalog
                    && let (Some(name), Some(rev)) =
                        (input["scenario"].as_str(), input["revision"].as_u64())
                    && input.as_object().is_some_and(|o| o.len() == 2)
                {
                    let pinned = runtime.catalog.get(name, Some(rev))?;
                    return json(StatusCode::CREATED, registry.launch(pinned, principal)?);
                }
                if input != serde_json::json!({})
                    && input != serde_json::json!({"scenario":runtime.scenario.name})
                {
                    return Err(Failure(400, "invalid_scenario"));
                }
            }
            json(
                StatusCode::CREATED,
                registry.create_bound(seed, &runtime.scenario.name, None, principal)?,
            )
        }
        ((Some("instances"), None, None), "GET") => {
            json(ok, registry.list(principal.map(|(_, u)| u))?)
        }
        ((Some("instances"), None, None), _) => Ok(wrong_method("GET, POST")),
        ((Some("instances"), Some(id), None), "GET") => json(ok, registry.inspect(parse_id(id)?)?),
        ((Some("instances"), Some(id), None), "DELETE") => {
            registry.delete(parse_id(id)?)?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        ((Some("instances"), Some(_), None), _) => Ok(wrong_method("DELETE, GET")),
        ((Some("instances"), Some(id), Some("reset")), _) => {
            if method != "POST" {
                return Ok(wrong_method("POST"));
            }
            json(ok, registry.reset(parse_id(id)?, seed)?)
        }
        ((Some("instances"), Some(id), Some("snapshot")), _) if runtime.dashboard => {
            if method != "GET" {
                return Ok(wrong_method("GET"));
            }
            let response = json(ok, registry.snapshot(parse_id(id)?)?)?;
            Ok((
                [
                    (header::CACHE_CONTROL, "no-store"),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                ],
                response,
            )
                .into_response())
        }
        ((Some("instances"), Some(id), Some("interactions")), "DELETE") => {
            registry.clear(parse_id(id)?)?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        (
            (
                Some("instances"),
                Some(id),
                Some(format @ ("interactions.json" | "interactions.csv")),
            ),
            _,
        ) => {
            if method != "GET" {
                return Ok(wrong_method("GET"));
            }
            let history = registry.history(parse_id(id)?)?;
            let response = if format == "interactions.json" {
                json(ok, history)?
            } else {
                (
                    [(header::CONTENT_TYPE, "text/csv; charset=utf-8")],
                    crate::instances::csv(history)?,
                )
                    .into_response()
            };
            Ok((
                [
                    (
                        header::CONTENT_DISPOSITION,
                        format!("attachment; filename=bis-{id}-{format}"),
                    ),
                    (header::CACHE_CONTROL, "no-store".to_owned()),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
                ],
                response,
            )
                .into_response())
        }
        ((Some("instances"), Some(id), Some("interactions")), _) => {
            if method != "GET" {
                return Ok(wrong_method("DELETE, GET"));
            }
            json(ok, registry.history(parse_id(id)?)?)
        }
        _ => Err(Failure(404, "route_not_found")),
    }
}

async fn read_body(runtime: &Runtime, body: Body) -> Result<axum::body::Bytes, Failure> {
    let read = to_bytes(body, MAX_BYTES);
    let result = if runtime.shared.is_some() {
        tokio::time::timeout(std::time::Duration::from_secs(30), read)
            .await
            .map_err(|_| Failure(408, "body_timeout"))?
    } else {
        read.await
    };
    result.map_err(|e| {
        if e.source()
            .is_some_and(|e| e.is::<http_body_util::LengthLimitError>())
        {
            Failure(413, "body_too_large")
        } else {
            Failure(400, "invalid_body")
        }
    })
}

fn normalize(
    parts: &axum::http::request::Parts,
    body: &[u8],
    route: &crate::engine::Route,
    path: Fields,
    contract: Option<&openapi::Contract>,
    warnings: &mut Vec<Warning>,
) -> Result<Conditions, Failure> {
    let (query, duplicate_query) = query_fields(parts.uri.query().unwrap_or_default())
        .map_err(|_| Failure(400, "invalid_query"))?;
    let needs_json = route.needs_json();
    let has_body = !body.is_empty();
    let json = if has_body && (needs_json || contract.is_some()) {
        serde_json::from_slice(body).ok()
    } else {
        None
    };
    let fields = Conditions {
        path,
        headers: header_fields(&parts.headers),
        query,
        json,
        ..Conditions::default()
    };
    if let Some(contract) = contract {
        let invalid_headers = parts
            .headers
            .keys()
            .filter(|k| !fields.headers.contains_key(k.as_str()))
            .map(|k| k.to_string())
            .collect();
        *warnings = contract
            .check(openapi::Request {
                method: &route.method,
                pattern: &route.path,
                fields: &fields,
                has_body,
                invalid_headers: &invalid_headers,
                duplicate_query: &duplicate_query,
            })
            .warnings;
        if contract.strict && !warnings.is_empty() {
            return Err(Failure(422, "contract_violation"));
        }
    }
    // Preserve the simulator's JSON parsing contract even in advisory mode.
    if needs_json && has_body && fields.json.is_none() {
        return Err(Failure(400, "invalid_json"));
    }
    Ok(fields)
}

fn execute<'a>(
    selection: Result<&'a crate::engine::Route, Failure>,
    input: &Conditions,
    mut records: Option<&mut Records>,
    selected: &mut Option<&'a str>,
) -> Result<Reply, Failure> {
    let route = selection?;
    let number = records
        .as_deref_mut()
        .and_then(|r| r.flow.as_mut())
        .map(|flow| flow.count(route.index))
        .transpose()?;
    let mut budget = Default::default();
    match route.decide(input, records.as_deref(), number, &mut budget)? {
        Decision::Matched(rule) => {
            *selected = Some(rule.name.as_str());
            rule.program
                .run(records, &input.path, input.json.as_ref(), None, &mut budget)
        }
        Decision::Fallback(Some(reply)) => Ok(reply.clone()),
        Decision::Fallback(None) => Err(Failure(404, "no_matching_rule")),
    }
}

fn dashboard_asset(path: &str, method: &str, body: &[u8]) -> Result<Response, Failure> {
    let (mime, content) = match path {
        "/dashboard/designer" => ("text/html; charset=utf-8", include_str!("designer.html")),
        "/dashboard/designer.js" => (
            "text/javascript; charset=utf-8",
            include_str!("designer.js"),
        ),
        "/dashboard/designer.css" => ("text/css; charset=utf-8", include_str!("designer.css")),
        "/dashboard" | "/dashboard/" => {
            ("text/html; charset=utf-8", include_str!("dashboard.html"))
        }
        "/dashboard/style.css" => ("text/css; charset=utf-8", include_str!("style.css")),
        "/dashboard/access.js" => ("text/javascript; charset=utf-8", include_str!("access.js")),
        "/dashboard/app.js" => ("text/javascript; charset=utf-8", include_str!("app.js")),
        _ => return Err(Failure(404, "route_not_found")),
    };
    if method != "GET" {
        return Ok(wrong_method("GET"));
    }
    if !body.is_empty() {
        return Err(Failure(400, "unexpected_body"));
    }
    Ok(([
        (header::CONTENT_TYPE, mime),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"),
    ], content).into_response())
}

async fn design(
    runtime: &Runtime,
    path: &str,
    method: &str,
    body: Body,
) -> Result<Response, Failure> {
    if path == "transforms" {
        if method != "GET" {
            return Ok(wrong_method("GET"));
        }
        if !read_body(runtime, body).await?.is_empty() {
            return Err(Failure(400, "unexpected_body"));
        }
        return Ok((
            [(header::CACHE_CONTROL, "no-store")],
            json(StatusCode::OK, runtime.policy.transforms.approved())?,
        )
            .into_response());
    }
    if matches!(path, "project-import" | "project-export") {
        if method != "POST" {
            return Ok(wrong_method("POST"));
        }
        let bytes = read_body(runtime, body).await?;
        let slot = runtime
            .design_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| Failure(503, "designer_busy"))?;
        let policy = runtime.policy.clone();
        let import = path == "project-import";
        let result = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            if import {
                crate::Project::design_import(&bytes, &policy).map(|v| {
                    ([(header::CONTENT_TYPE, "application/json")], v.to_string()).into_response()
                })
            } else {
                crate::Project::design_export(&bytes, &policy)
                    .map(|data| ([(header::CONTENT_TYPE, "application/zip")], data).into_response())
            }
        })
        .await
        .map_err(|_| Failure(500, "designer_unavailable"))?;
        let response = match result {
            Ok(response) => response,
            Err(message) => json(
                StatusCode::UNPROCESSABLE_ENTITY,
                serde_json::json!({"error":"invalid_project","message":message}),
            )?,
        };
        return Ok((
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            response,
        )
            .into_response());
    }
    let template = match path {
        "validate" | "openapi" => None,
        _ => Some(
            path.strip_prefix("templates/")
                .and_then(crate::designer::template)
                .ok_or(Failure(404, "route_not_found"))?,
        ),
    };
    let allowed = if template.is_some() { "GET" } else { "POST" };
    if method != allowed {
        return Ok(wrong_method(allowed));
    }
    let bytes = read_body(runtime, body).await?;
    let source = if let Some(text) = template {
        if !bytes.is_empty() {
            return Err(Failure(400, "unexpected_body"));
        }
        text.to_owned()
    } else {
        String::from_utf8(bytes.to_vec()).map_err(|_| Failure(400, "invalid_utf8"))?
    };
    let slot = runtime
        .design_slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| Failure(503, "designer_busy"))?;
    let openapi = path == "openapi";
    let transforms = runtime.policy.transforms.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        crate::designer::prepare(&source, openapi, &transforms)
    })
    .await
    .map_err(|_| Failure(500, "designer_unavailable"))?;
    let response = match result {
        Ok(doc) => json(StatusCode::OK, doc)?,
        Err(message) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({
                "error":"invalid_document", "message":message
            }),
        )?,
    };
    Ok((
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        response,
    )
        .into_response())
}

async fn catalog(
    runtime: &Runtime,
    path: &str,
    method: &str,
    body: Body,
) -> Result<Response, Failure> {
    let bytes = read_body(runtime, body).await?;
    if method != "PUT" && !bytes.is_empty() {
        return Err(Failure(400, "unexpected_body"));
    }
    let mut parts = path.split('/');
    let resource = (parts.next(), parts.next(), parts.next());
    if parts.next().is_some() {
        return Err(Failure(404, "route_not_found"));
    }
    let entries = &runtime.catalog;
    let ok = StatusCode::OK;
    let response = match resource {
        (Some("scenarios"), None, None) if method == "GET" => json(ok, entries.list()?)?,
        (Some("scenarios"), Some(name), None) if method == "GET" => {
            let value = entries.get(name, None)?;
            let mut draft = crate::Project::draft(&value.document)?;
            draft["revision"] = value.revision.into();
            draft["warnings"] = serde_json::json!(value.scenario.warnings());
            json(ok, draft)?
        }
        (Some("scenarios"), _, None) => wrong_method("GET"),
        (Some("scenarios"), Some(name), Some(revision)) => {
            let expected = revision
                .parse::<u64>()
                .ok()
                .filter(|n| n.to_string() == revision)
                .ok_or(Failure(400, "invalid_revision"))?;
            match method {
                "DELETE" => {
                    entries.delete(name, expected)?;
                    StatusCode::NO_CONTENT.into_response()
                }
                "PUT" => {
                    let slot = runtime
                        .design_slots
                        .clone()
                        .try_acquire_owned()
                        .map_err(|_| Failure(503, "designer_busy"))?;
                    let policy = runtime.policy.clone();
                    let result = tokio::task::spawn_blocking(move || {
                        let _slot = slot;
                        let document = if bytes.starts_with(b"PK") {
                            crate::Project::import(&bytes)?.catalog_document()
                        } else {
                            let source = std::str::from_utf8(&bytes)
                                .map_err(|_| "invalid UTF-8".to_string())?;
                            crate::designer::prepare(source, false, &policy.transforms)?.document
                        };
                        let scenario = policy.compile(&document)?;
                        Ok::<_, String>((scenario, document))
                    })
                    .await
                    .map_err(|_| Failure(500, "designer_unavailable"))?;
                    match result {
                        Err(message) => json(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            serde_json::json!({"error":"invalid_document","message":message}),
                        )?,
                        Ok((scenario, document)) => {
                            if scenario.name != name {
                                return Err(Failure(400, "name_mismatch"));
                            }
                            json(
                                if expected == 0 {
                                    StatusCode::CREATED
                                } else {
                                    ok
                                },
                                entries.save(scenario, document, expected)?,
                            )?
                        }
                    }
                }
                _ => wrong_method("DELETE, PUT"),
            }
        }
        _ => return Err(Failure(404, "route_not_found")),
    };
    Ok((
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        response,
    )
        .into_response())
}

async fn dispatch(State(runtime): State<Arc<Runtime>>, request: Request) -> Response {
    let (operation, _) = audit_target(request.uri().path(), request.method().as_str());
    let response = serve(&runtime, request).await.unwrap_or_else(failure);
    if !runtime.instances.diagnostics.json()
        && let Some(ErrorReason(code)) = response.extensions().get::<ErrorReason>()
    {
        eprintln!("reason={code} status={}", response.status().as_u16());
    }
    runtime
        .instances
        .diagnostics
        .request(operation, response.status().as_u16());
    response
}

async fn serve(runtime: &Runtime, request: Request) -> Result<Response, Failure> {
    let path = request.uri().path();
    if runtime.scenario.initial.is_some()
        && matches!(path, "/healthz" | "/readyz")
        && request.method() == "GET"
    {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let Some(shared) = &runtime.shared else {
        return authorized(runtime, request, None).await;
    };
    if runtime.dashboard && (path == "/dashboard" || path.starts_with("/dashboard/")) {
        return authorized(runtime, request, None).await;
    }
    let user = match shared.authenticate(request.headers()) {
        Ok(user) => user,
        Err(error) => {
            shared.log(None, "authenticate", None, 401);
            return Err(error);
        }
    };
    let (operation, id) = audit_target(path, request.method().as_str());
    let result = match shared
        .admit(user)
        .and_then(|_| authorize(runtime, user, path, request.method().as_str()))
    {
        Ok(()) => match user.slots.try_acquire() {
            Ok(_permit) => authorized(runtime, request, Some((shared, user))).await,
            Err(_) => Err(Failure(429, "concurrency_limit")),
        },
        Err(error) => Err(error),
    };
    let mut response = result.unwrap_or_else(failure);
    shared.log(Some(user), operation, id, response.status().as_u16());
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

fn audit_target(path: &str, method: &str) -> (&'static str, Option<u64>) {
    let Some(admin) = path.strip_prefix("/admin/v1/") else {
        return (
            "simulate",
            path.strip_prefix("/instances/")
                .and_then(|s| s.split('/').next()?.parse().ok()),
        );
    };
    let mut parts = admin.split('/');
    let resource = parts.next();
    let id = parts.next().and_then(|s| s.parse().ok());
    let operation = match (resource, parts.next(), method) {
        (Some("instances"), Some("access"), _) => "share",
        (Some("instances"), Some("controls" | "messages"), _) => "control",
        (Some("instances"), Some("reset"), _) => "reset",
        (Some("instances"), Some("redeliver"), _) => "redeliver",
        (Some("instances"), Some("interactions"), "DELETE") => "clear",
        (Some("instances"), None, "POST") => "create",
        (Some("instances"), None, "DELETE") => "delete",
        (Some("scenarios"), _, "DELETE") => "delete_scenario",
        (Some("scenarios"), _, "PUT") => "save_scenario",
        (Some("designer"), _, _) => "design",
        _ => "inspect",
    };
    (operation, id)
}

fn authorize(runtime: &Runtime, user: &User, path: &str, method: &str) -> Result<(), Failure> {
    let forbidden = || Failure(403, "forbidden");
    if let Some(prefix) = path.strip_prefix("/instances/") {
        let id = parse_id(prefix.split('/').next().unwrap_or_default())?;
        return runtime.instances.authorize(id, user, true);
    }
    let admin = path
        .strip_prefix("/admin/v1/")
        .ok_or(Failure(404, "route_not_found"))?;
    if let Some(prefix) = admin.strip_prefix("instances/") {
        let mut parts = prefix.split('/');
        let id = parse_id(parts.next().unwrap_or_default())?;
        let read = method == "GET"
            || (method == "POST" && matches!(parts.next(), Some("verify" | "verify-messages")));
        return runtime.instances.authorize(id, user, !read);
    }
    match (admin, method) {
        ("instances" | "workspace" | "session" | "scenarios", "GET") => Ok(()),
        ("instances", "POST") if user.role != Role::Viewer => Ok(()),
        ("audit" | "metrics", "GET") if user.role == Role::Admin => Ok(()),
        (s, _)
            if user.designer()
                && (s.starts_with("designer/")
                    || s.starts_with("scenarios/")
                    || s == "scenarios") =>
        {
            Ok(())
        }
        _ => Err(forbidden()),
    }
}

async fn authorized(
    runtime: &Runtime,
    mut request: Request,
    principal: Option<(&Shared, &User)>,
) -> Result<Response, Failure> {
    if principal.is_some() {
        request.headers_mut().remove("x-bis-key");
    }
    let (parts, body) = request.into_parts();
    let method = parts.method.as_str();
    let path = parts.uri.path();
    let scenario = &runtime.scenario;
    let (path, ticket) = if scenario.initial.is_some() {
        if runtime.dashboard && (path == "/dashboard" || path.starts_with("/dashboard/")) {
            return dashboard_asset(path, method, &read_body(runtime, body).await?);
        }
        if let Some(admin_path) = path.strip_prefix("/admin/v1/") {
            if runtime.enable_catalog
                && (admin_path == "scenarios" || admin_path.starts_with("scenarios/"))
            {
                return catalog(runtime, admin_path, method, body).await;
            }
            if runtime.dashboard
                && let Some(operation) = admin_path.strip_prefix("designer/")
            {
                return design(runtime, operation, method, body).await;
            }
            if let Some(id) = admin_path
                .strip_prefix("instances/")
                .and_then(|p| p.strip_suffix("/controls"))
                && !id.contains('/')
            {
                if method != "POST" {
                    return Ok(wrong_method("POST"));
                }
                let ticket = runtime.instances.ticket(parse_id(id)?)?;
                let scenario = ticket.pinned.as_ref().map_or(scenario, |p| &p.scenario);
                if !scenario.initial.as_ref().is_some_and(|s| s.flow.is_some()) {
                    return Err(Failure(404, "route_not_found"));
                }
                let bytes = read_body(runtime, body).await?;
                if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
                    return Err(Failure(400, "invalid_control"));
                }
                let input: Control =
                    serde_json::from_slice(&bytes).map_err(|_| Failure(400, "invalid_control"))?;
                return json(StatusCode::OK, ticket.control(input)?);
            }
            let bytes = read_body(runtime, body).await?;
            // A reader grant may have been revoked while the body was in flight.
            if let Some((_, user)) = principal {
                authorize(runtime, user, path, method)?;
            }
            return admin(runtime, principal, admin_path, method, &bytes);
        }
        let prefix = path
            .strip_prefix("/instances/")
            .ok_or(Failure(404, "route_not_found"))?;
        let (id, relative) = prefix.split_at(prefix.find('/').unwrap_or(prefix.len()));
        let ticket = runtime.instances.ticket(parse_id(id)?)?;
        (
            if relative.is_empty() { "/" } else { relative },
            Some(ticket),
        )
    } else {
        (path, None)
    };

    let pinned = ticket.as_ref().and_then(|t| t.pinned.clone());
    let scenario = pinned.as_ref().map_or(scenario, |p| &p.scenario);
    // Never hold a lock while waiting for the client. A reset invalidates this ticket.
    let bytes = read_body(runtime, body).await;
    let mut allow = None;
    let mut pattern = None;
    let mut warnings = Vec::new();
    let mut input = Conditions::default();
    let mut delay_slot = None;
    let selection = bytes.and_then(|body| {
        let route = scenario.route(path, method).map_err(|miss| match miss {
            Miss::Path => Failure(404, "route_not_found"),
            Miss::Method(methods) => {
                allow = Some(methods);
                Failure(405, "method_not_allowed")
            }
        })?;
        pattern = Some(route.path.as_str());
        input = normalize(
            &parts,
            &body,
            route,
            route.capture(path),
            scenario.contract.as_ref(),
            &mut warnings,
        )?;
        // Reserve before consuming counters or staging effects. Busy routes cannot
        // change behavior merely because a different request finished sleeping.
        if route.rules.iter().any(|r| r.program.delay_ms() > 0)
            || route.fallback.as_ref().is_some_and(|r| r.delay_ms > 0)
        {
            delay_slot = Some(
                runtime
                    .delays
                    .try_acquire()
                    .map_err(|_| Failure(503, "delay_limit"))?,
            );
        }
        Ok(route)
    });
    let mut name = None;
    let result = if let Some(ticket) = ticket {
        ticket.commit(
            timestamp(),
            method,
            pattern,
            warnings,
            |records, warnings| {
                let result = execute(selection, &input, Some(records), &mut name);
                if let (Ok(reply), Some(pattern), Some(contract)) =
                    (&result, pattern, &scenario.contract)
                {
                    warnings.extend(contract.check_response(method, pattern, reply).warnings);
                    warnings.truncate(crate::schema::MAX_WARNINGS);
                }
                (name, result)
            },
        )
    } else {
        execute(selection, &input, None, &mut name)
    };
    if let (Err(Failure(405, _)), Some(allowed)) = (&result, allow) {
        return Ok(wrong_method(&allowed));
    }
    let response = result?;
    if !runtime.instances.diagnostics.json() {
        eprintln!(
            "scenario={} route={} {} rule={} status={}",
            scenario.name,
            method,
            pattern.unwrap_or("<unknown>"),
            name.unwrap_or("<fallback>"),
            response.status
        );
    }
    drop(input);
    let response = reply(response).await;
    drop(delay_slot);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn delay_capacity_precedes_mutation_and_sleeps_outside_the_lock() {
        let text =
            include_str!("../examples/resilience.yaml").replace("delay_ms: 100", "delay_ms: 30000");
        let runtime = Workspace::open(
            &text,
            None,
            false,
            WorkspaceOptions {
                shared: None,
                database: None,
                database_limit_mib: 512,
                history_limit: 256,
                history_ttl_seconds: None,
                dashboard: false,
                catalog: false,
                catalog_webhooks: false,
            },
        )
        .unwrap()
        .0;
        let seed = runtime.scenario.initial.as_ref().unwrap();
        runtime.instances.create(seed, "receipt-retries").unwrap();
        let post = || {
            Request::post("/instances/1/reports")
                .body(Body::empty())
                .unwrap()
        };
        let all = runtime.delays.try_acquire_many(MAX_DELAYS as u32).unwrap();
        assert!(matches!(
            serve(&runtime, post()).await,
            Err(Failure(503, "delay_limit"))
        ));
        drop(all);
        let _lost = serve(&runtime, post()).await.unwrap();
        // The rejected attempt did not consume the first-request fault.
        let mut delayed = std::pin::pin!(serve(&runtime, post()));
        tokio::select! {
            biased;
            _=&mut delayed=>panic!("second reply must wait"),
            _=tokio::task::yield_now()=>{}
        }
        assert_eq!(runtime.delays.available_permits(), MAX_DELAYS - 1);
        let result=runtime.instances.verify(1,br#"{"expectations":[{"method":"POST","status":503},{"method":"POST","outcome":"disconnect"},{"method":"POST","outcome":"delayed"}]}"#).unwrap();
        assert_eq!(result["passed"], true);
        runtime.instances.reset(1, seed).unwrap();
    }
}
