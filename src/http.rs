use crate::{
    MAX_BYTES, Scenario,
    engine::{Conditions, Decision, Fields, Miss, Reply},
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

pub fn app(scenario: Scenario) -> Router {
    Router::new()
        .fallback(dispatch)
        .with_state(Arc::new(scenario))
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

fn query_fields(raw: &str) -> Result<Fields, ()> {
    let mut fields = Fields::new();
    let mut duplicates = BTreeSet::new();
    for pair in raw.split('&').filter(|s| !s.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode(key)?;
        if fields.insert(key.clone(), decode(value)?).is_some() {
            duplicates.insert(key);
        }
    }
    for key in duplicates {
        fields.remove(&key);
    }
    Ok(fields)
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

fn error(status: StatusCode, code: &'static str) -> Response {
    eprintln!("reason={code} status={}", status.as_u16());
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        format!(r#"{{"error":"{code}"}}"#),
    )
        .into_response()
}

fn reply(response: &Reply) -> Response {
    // All status codes were range-checked before binding.
    let Ok(status) = StatusCode::from_u16(response.status) else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "invalid_status");
    };
    match &response.json {
        Some(json) => (
            status,
            [(header::CONTENT_TYPE, "application/json")],
            json.clone(),
        )
            .into_response(),
        None => (status, Body::empty()).into_response(),
    }
}

async fn dispatch(State(scenario): State<Arc<Scenario>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let body = match to_bytes(body, MAX_BYTES).await {
        Ok(body) => body,
        Err(e)
            if e.source()
                .is_some_and(|e| e.is::<http_body_util::LengthLimitError>()) =>
        {
            return error(StatusCode::PAYLOAD_TOO_LARGE, "body_too_large");
        }
        Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_body"),
    };
    let route = match scenario.route(parts.uri.path(), parts.method.as_str()) {
        Ok(route) => route,
        Err(Miss::Path) => return error(StatusCode::NOT_FOUND, "route_not_found"),
        Err(Miss::Method(allow)) => {
            return (
                [(header::ALLOW, allow)],
                error(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"),
            )
                .into_response();
        }
    };
    let Ok(query) = query_fields(parts.uri.query().unwrap_or_default()) else {
        return error(StatusCode::BAD_REQUEST, "invalid_query");
    };
    let json = if route.needs_json() && !body.is_empty() {
        match serde_json::from_slice(&body) {
            Ok(value) => Some(value),
            Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_json"),
        }
    } else {
        None
    };
    let request = Conditions {
        headers: header_fields(&parts.headers),
        query,
        json,
    };
    let (name, response) = match route.decide(&request) {
        Decision::Matched(rule) => (rule.name.as_str(), reply(&rule.reply)),
        Decision::Fallback(Some(fallback)) => ("<fallback>", reply(fallback)),
        Decision::Fallback(None) => return error(StatusCode::NOT_FOUND, "no_matching_rule"),
    };
    eprintln!(
        "scenario={} route={} {} rule={name} status={}",
        scenario.name,
        route.method,
        route.path,
        response.status().as_u16()
    );
    response
}
