use super::{Server, TIMEOUT, send};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    thread,
};

const CONFIG: &str = "examples/reporting-stateful.yaml";
const ADMIN: &str = "/admin/v1/instances";

pub(super) fn call(addr: SocketAddr, target: &str, body: &str, status: u16) -> Value {
    let reply = send(addr, target, "", body);
    assert_eq!(reply.status, status, "{target}: {}", reply.body);
    if status == 204 {
        assert!(reply.body.is_empty());
        return Value::Null;
    }
    reply.json()
}

#[test]
fn managed_lifecycle() {
    let server = Server::start(CONFIG);
    check_lifecycle(server.1);
}

pub(super) fn check_lifecycle(addr: SocketAddr) {
    let get = |path: &str| call(addr, &format!("GET {path}"), "", 200);
    assert_eq!(get(ADMIN), json!([]));
    call(
        addr,
        "POST /admin/v1/instances",
        r#"{"scenario":"unknown"}"#,
        400,
    );
    call(addr, "POST /reports", "{}", 404);
    for (id, body) in [(1, ""), (2, r#"{"scenario":"reporting-stateful"}"#)] {
        let created = call(addr, "POST /admin/v1/instances", body, 201);
        assert_eq!(created["id"], id);
        assert_eq!(created["base_path"], format!("/instances/{id}"));
        assert_eq!(created["generation"], 0);
        assert_eq!(created["records"], 1);
    }
    assert_eq!(get(ADMIN).as_array().unwrap().len(), 2);
    let sample = get("/instances/1/reports/sample");
    assert_eq!(sample["validation"], "ACCEPTED");
    let submit = |id, json: &str| call(addr, &format!("POST /instances/{id}/reports"), json, 201);
    assert_eq!(
        submit(1, include_str!("../../examples/report.json")),
        json!({"reference":"1"})
    );
    assert_eq!(
        call(addr, "GET /instances/2/reports/1", "", 404)["error"],
        "record_not_found"
    );
    assert_eq!(
        submit(2, r#"{"private":"unique-marker"}"#)["reference"],
        "1"
    );
    assert_eq!(get("/instances/1/reports/1")["trade"]["trade"], "T-001");
    assert_eq!(
        get("/instances/2/reports/1")["trade"]["private"],
        "unique-marker"
    );
    assert_eq!(submit(1, "[]")["reference"], "2");
    let reset = call(addr, "POST /admin/v1/instances/1/reset", "", 200);
    assert_eq!(reset["generation"], 1);
    assert_eq!(reset["records"], 1);
    call(addr, "GET /instances/1/reports/1", "", 404);
    assert_eq!(get("/instances/1/reports/sample"), sample);
    assert_eq!(
        get("/instances/2/reports/1")["trade"]["private"],
        "unique-marker"
    );
    assert_eq!(submit(1, "null")["reference"], "1");
    let history = get("/admin/v1/instances/1/interactions");
    assert_eq!(history[1]["rule"], "submit");
    assert_eq!(history[1]["generation"], 0);
    assert_eq!(history[4]["generation"], 1);
    assert_eq!(history[4]["outcome"], "record_not_found");
    assert_eq!(history[4]["rule"], "poll");
    assert_eq!(history[4]["route"], "/reports/{id}");
    assert_eq!(history[6]["sequence"], 7);
    assert_eq!(get("/admin/v1/instances/1")["interactions"], 7);
    assert!(
        !get("/admin/v1/instances/2/interactions")
            .to_string()
            .contains("unique-marker")
    );
    call(addr, "DELETE /admin/v1/instances/1", "", 204);
    for target in [
        "GET /instances/1/reports/sample",
        "GET /admin/v1/instances/1/interactions",
        "POST /admin/v1/instances/1/reset",
        "DELETE /admin/v1/instances/1",
    ] {
        assert_eq!(call(addr, target, "", 404)["error"], "instance_not_found");
    }
    assert_eq!(get(ADMIN)[0]["id"], 2);
    assert_eq!(call(addr, "POST /admin/v1/instances", "{}", 201)["id"], 3);
}

#[test]
fn writes_are_atomic_and_reset_replaces_mutated_seed() {
    let server = Server::start("tests/fixtures/transactions.yaml");
    let addr = server.1;
    call(addr, "POST /admin/v1/instances", "", 201);
    let seed = || call(addr, "GET /instances/1/entries/seed", "", 200);
    let original = seed();
    let fail = call(
        addr,
        "PUT /instances/1/entries/seed?fail=true",
        "false",
        404,
    );
    assert_eq!(fail["error"], "record_not_found");
    assert_eq!(seed(), original);
    // The write fits but the expanded reply is too large. Roll back both ID and record.
    let large = format!(r#""{}""#, "a".repeat(super::MAX_BYTES - 2));
    assert_eq!(
        call(addr, "PUT /instances/1/entries/seed", &large, 422)["error"],
        "expanded_json_limit"
    );
    assert_eq!(seed(), original);
    let data = json!({"literal":"${vars.id}","list":[null, 1, true]});
    let result = call(
        addr,
        "PUT /instances/1/entries/seed",
        &data.to_string(),
        200,
    );
    assert_eq!(result, json!({"key":"seed","saved":data,"sequence":"2"}));
    assert_eq!(seed(), data);
    call(addr, "POST /admin/v1/instances/1/reset", "", 200);
    assert_eq!(seed(), original);
    assert_eq!(
        call(addr, "PUT /instances/1/entries/seed", "null", 200)["sequence"],
        "2"
    );
}

#[test]
fn errors_and_fallbacks_are_recorded_without_request_secrets() {
    let server = Server::start("tests/fixtures/transactions.yaml");
    let addr = server.1;
    call(addr, "POST /admin/v1/instances", "", 201);
    let cases = [
        ("GET /instances/1/secret", "", 404, "route_not_found"),
        (
            "POST /instances/1/entries/secret",
            "",
            405,
            "method_not_allowed",
        ),
        ("PUT /instances/1/entries/secret", "", 400, "missing_json"),
        (
            "PUT /instances/1/entries/secret",
            "{secret",
            400,
            "invalid_json",
        ),
        (
            "POST /instances/1/limited?secret=%zz",
            "",
            400,
            "invalid_query",
        ),
        ("POST /instances/1/limited?secret=yes", "", 403, "fallback"),
    ];
    for (target, body, status, _) in cases {
        assert_eq!(
            send(addr, target, "X-Secret: secret\r\n", body).status,
            status
        );
    }
    let history = call(addr, "GET /admin/v1/instances/1/interactions", "", 200);
    assert!(!history.to_string().contains("secret"));
    for (i, (_, _, status, reason)) in cases.iter().enumerate() {
        assert_eq!(history[i]["status"], *status);
        assert_eq!(history[i]["outcome"], *reason);
        assert_eq!(history[i]["correlation_id"], format!("1-{}", i + 1));
        assert!(history[i]["timestamp_ms"].is_u64());
    }
}

#[test]
fn concurrent_submissions_have_independent_sequences_and_data() {
    let server = Server::start(CONFIG);
    let addr = server.1;
    for _ in 0..2 {
        call(addr, "POST /admin/v1/instances", "", 201);
    }
    thread::scope(|scope| {
        for n in 0..24 {
            scope.spawn(move || {
                let base = format!("/instances/{}/reports", n % 2 + 1);
                let result = call(addr, &format!("POST {base}"), &n.to_string(), 201);
                let id = result["reference"].as_str().unwrap();
                assert_eq!(call(addr, &format!("GET {base}/{id}"), "", 200)["trade"], n);
            });
        }
    });
    for id in 1..=2 {
        let info = call(addr, &format!("GET {ADMIN}/{id}"), "", 200);
        assert_eq!(info["records"], 13);
        assert_eq!(info["interactions"], 24);
        assert_eq!(
            call(addr, &format!("POST /instances/{id}/reports"), "0", 201)["reference"],
            "13"
        );
    }
}

#[test]
fn slow_body_cannot_cross_a_lifecycle_boundary() {
    let server = Server::start(CONFIG);
    let addr = server.1;
    call(addr, "POST /admin/v1/instances", "", 201);
    for (operation, status, expected) in [
        ("POST /admin/v1/instances/1/reset", 200, 409),
        ("DELETE /admin/v1/instances/1", 204, 404),
    ] {
        let mut socket = TcpStream::connect_timeout(&addr, TIMEOUT).unwrap();
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        socket.set_write_timeout(Some(TIMEOUT)).unwrap();
        socket.write_all(b"POST /instances/1/reports HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n").unwrap();
        // The adapter requested body bytes after obtaining the instance ticket.
        let mut interim = [0u8; 25];
        socket.read_exact(&mut interim).unwrap();
        assert_eq!(&interim, b"HTTP/1.1 100 Continue\r\n\r\n");
        call(addr, operation, "", status);
        socket.write_all(b"{}").unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        assert!(
            response.starts_with(&format!("HTTP/1.1 {expected} ")),
            "{response}"
        );
        if expected == 409 {
            assert_eq!(
                call(addr, "GET /admin/v1/instances/1/interactions", "", 200),
                json!([])
            );
            assert_eq!(
                call(addr, "POST /instances/1/reports", "{}", 201)["reference"],
                "1"
            );
        }
    }
}
