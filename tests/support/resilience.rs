use super::{Server, TIMEOUT, managed::call, send};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Instant,
};

const FILE: &str = "examples/resilience.yaml";
const CREATE: &str = "POST /admin/v1/instances";
const POST: &str = "POST /instances/1/reports";
const POLL: &str = "GET /instances/1/institutions/ACME/reports/1";
const VERIFY: &str = "POST /admin/v1/instances/1/verify";
const HISTORY: &str = "GET /admin/v1/instances/1/interactions";
const PLAN: &str = include_str!("../../examples/verify.json");

fn disconnect(a: SocketAddr) {
    let mut socket = TcpStream::connect_timeout(&a, TIMEOUT).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    write!(
        socket,
        "{POST} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    )
    .unwrap();
    let mut bytes = Vec::new();
    if let Err(e) = socket.read_to_end(&mut bytes) {
        assert!(
            matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ),
            "{e}"
        );
    }
    // A client may see headers before the stream is aborted. It must not get a complete reply.
    let text = String::from_utf8_lossy(&bytes).to_lowercase();
    assert!(
        text.is_empty()
            || (text.contains("transfer-encoding: chunked") && !text.ends_with("\r\n0\r\n\r\n")),
        "{text}"
    );
}

pub(super) fn exercise(a: SocketAddr) {
    call(a, CREATE, "", 201);
    disconnect(a);
    let summary = call(a, "GET /admin/v1/instances/1", "", 200);
    assert_eq!(summary["records"], 1);
    assert_eq!(summary["workflow"]["pending"], 1);
    let start = Instant::now();
    assert_eq!(call(a, POST, "", 201)["reference"], "1");
    assert!(start.elapsed().as_millis() >= 95);
    let missing = call(a, VERIFY, PLAN, 200);
    assert_eq!(missing["reason"], "missing_request");
    assert_eq!(missing["expectation"], 3);
    assert_eq!(send(a, POLL, "", "").status, 503);
    let invalid = send(a, POLL, "", "");
    assert_eq!((invalid.status, invalid.body.as_str()), (200, "{"));
    call(
        a,
        "POST /admin/v1/instances/1/controls",
        r#"{"advance_ms":5000}"#,
        200,
    );
    let receipt = call(a, POLL, "", 200);
    assert_eq!(
        receipt,
        json!({"institution":"ACME","reference":"1","report":{"technical":"ACCEPTED"}})
    );
    let history = call(a, HISTORY, "", 200);
    assert!(!history.to_string().contains("ACME"));
    assert_eq!(
        history[3]["warnings"],
        json!([{"location":"response.body","code":"invalid_json"}])
    );
    assert!(history[5].get("warnings").is_none());
    assert_eq!(
        call(a, VERIFY, PLAN, 200),
        json!({"passed":true,"matched":5,"through_sequence":6})
    );
    assert_eq!(call(a, HISTORY, "", 200), history);
    call(a, POLL, "", 200);
    let duplicate = call(a, VERIFY, PLAN, 200);
    assert_eq!(duplicate["reason"], "unexpected_request");
    assert_eq!(duplicate["actual"]["sequence"], 7);
    assert_eq!(
        call(
            a,
            VERIFY,
            r#"{"after_sequence":5,"expectations":[{"method":"GET","count":2,"generation":0}]}"#,
            200
        )["passed"],
        true
    );
    call(a, "POST /admin/v1/instances/1/reset", "", 200);
    disconnect(a);
    assert_eq!(
        call(
            a,
            VERIFY,
            r#"{"after_sequence":7,"expectations":[{"method":"POST","generation":1,"outcome":"disconnect"}]}"#,
            200
        )["passed"],
        true
    );
}

#[test]
fn retry_replay_and_assertions() {
    let server = Server::start(FILE);
    exercise(server.1);
}

#[test]
fn incomplete_history_never_passes() {
    let server = Server::with_options(FILE, &["--history-limit", "1"]);
    let a = server.1;
    call(a, CREATE, "", 201);
    call(a, CREATE, "", 201);
    let empty = r#"{"expectations":[]}"#;
    for body in [
        "",
        "[]",
        r#"{"expectations":[["GET"]]}"#,
        r#"{"expectations":[{"method":"GET","count":0}]}"#,
        r#"{"expectations":[{"method":"GET","count":1025}]}"#,
        r#"{"expectations":[{"method":"GET","other":null}]}"#,
        r#"{"expectations":[{"method":"GET","route":null}]}"#,
        r#"{"expectations":[],"expectations":[]}"#,
    ] {
        call(a, VERIFY, body, 400);
    }
    call(a, VERIFY, r#"{"after_sequence":1,"expectations":[]}"#, 409);
    assert_eq!(send(a, POLL, "", "").status, 503);
    assert_eq!(send(a, POLL, "", "").status, 200);
    assert_eq!(call(a, VERIFY, empty, 409)["error"], "history_incomplete");
    let mismatch = call(
        a,
        VERIFY,
        r#"{"after_sequence":1,"expectations":[{"method":"GET","status":201}]}"#,
        200,
    );
    assert_eq!(mismatch["reason"], "status");
    assert_eq!(mismatch["occurrence"], 1);
    call(a, "DELETE /admin/v1/instances/1/interactions", "", 204);
    call(a, VERIFY, empty, 409);
    assert_eq!(
        call(a, "POST /admin/v1/instances/2/verify", empty, 200)["passed"],
        true
    );
}

#[test]
fn restart_preserves_fault_attempts_and_verification_window() {
    let file = std::env::temp_dir().join(format!("bis-verify-{}.sqlite", std::process::id()));
    assert!(!file.exists());
    let start = || Server::with_options(FILE, &["--database", file.to_str().unwrap()]);
    let server = start();
    call(server.1, CREATE, "", 201);
    disconnect(server.1);
    drop(server);
    let server = start();
    call(server.1, POST, "", 201);
    assert_eq!(
        call(
            server.1,
            VERIFY,
            r#"{"expectations":[{"method":"POST","count":2}]}"#,
            200
        )["passed"],
        true
    );
    drop(server);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn strict_input_and_advisory_output_are_independent() {
    let server = Server::with_options(FILE, &["--strict"]);
    let a = server.1;
    call(a, CREATE, "", 201);
    call(a, "GET /instances/1/institutions/X/reports/secret", "", 422);
    let first = call(a, HISTORY, "", 200);
    assert_eq!(first[0]["warnings"][0]["location"], "path.reference");
    assert!(!first.to_string().contains("secret"));
    assert_eq!(send(a, POLL, "", "").status, 503);
    assert_eq!(send(a, POLL, "", "").body, "{");

    let doc = include_str!("../../examples/resilience.yaml")
        .replace(
            "reference: { type: string }",
            "reference: { type: integer }",
        )
        .replace("name: receipt-retries", "name: mismatch");
    let catalog = Server::with_options(FILE, &["--strict", "--catalog"]);
    let a = catalog.1;
    call(a, "PUT /admin/v1/scenarios/mismatch/0", &doc, 201);
    call(a, CREATE, r#"{"scenario":"mismatch","revision":1}"#, 201);
    disconnect(a);
    call(a, POST, "", 201);
    assert_eq!(
        call(a, HISTORY, "", 200)[1]["warnings"][0],
        json!({"location":"response.body.reference","code":"type"})
    );
}
