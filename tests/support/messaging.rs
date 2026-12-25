use super::{Server, managed::call};
use serde_json::json;
use std::net::SocketAddr;

const CONFIG: &str = "examples/reporting-messaging.yaml";
const ADMIN: &str = "POST /admin/v1/instances";
const CONTROL: &str = "POST /admin/v1/instances/1/controls";
const MESSAGES: &str = "POST /admin/v1/instances/1/messages";
const STATUS: &str = "GET /admin/v1/instances/1/messages";

#[test]
fn reporting_and_controls() {
    let server = Server::start(CONFIG);
    check(server.1);
}

pub(super) fn check(addr: SocketAddr) {
    for _ in 0..2 {
        call(addr, ADMIN, "", 201);
    }
    let advance = |ms| call(addr, CONTROL, &json!({"advance_ms":ms}).to_string(), 200);
    let status = || call(addr, STATUS, "", 200);
    let verify = |count| {
        call(
            addr,
            "POST /admin/v1/instances/1/verify-messages",
            &json!({"generation":0,"queue":"audit","state":"ready","count":count}).to_string(),
            200,
        )
    };
    let change = |id, action: serde_json::Value, code| {
        call(
            addr,
            MESSAGES,
            &json!({"generation":0,"command":{"copy":{"id":id,"attempt":0,"action":action}}})
                .to_string(),
            code,
        )
    };
    for suffix in ["", "?outcome=reject", "?outcome=hold"] {
        call(
            addr,
            &format!("POST /instances/1/reports{suffix}"),
            "{}",
            201,
        );
    }
    call(addr, "GET /instances/1/reports/1?simulate=outage", "", 503);
    advance(4999);
    assert_eq!(status()["copies"], json!([]));
    advance(1);
    let data = status();
    let items = data["copies"].as_array().unwrap();
    assert_eq!(items.len(), 6);
    assert_eq!(items[0]["event"], items[1]["event"]);
    assert_ne!(items[0]["queue"], items[1]["queue"]);
    assert_eq!(items[0]["correlation_id"], "1");
    assert_eq!(items[0]["queue"], "audit");
    assert_eq!(verify(3)["passed"], true);
    assert_eq!(verify(4)["passed"], false);
    change(1, json!("duplicate"), 200);
    change(1, json!({"delay":{"ms":5}}), 200);
    assert_eq!(verify(3)["passed"], true);
    advance(5);
    assert_eq!(verify(4)["passed"], true);
    change(1, json!("drop"), 200);
    change(1, json!("drop"), 409);
    advance(9995);
    assert_eq!(
        call(addr, "GET /instances/1/reports/2", "", 200)["correction_required"],
        true
    );
    assert_eq!(status()["copies"].as_array().unwrap().len(), 10);
    assert_eq!(
        call(addr, "GET /admin/v1/instances/2/messages", "", 200)["copies"],
        json!([])
    );
    call(addr, "POST /admin/v1/instances/1/reset", "", 200);
    assert_eq!(status()["copies"], json!([]));
    change(1, json!("duplicate"), 409);
}

#[test]
fn full_audit_queue_never_leaves_a_partial_transition() {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        file.path(),
        include_str!("../../examples/reporting-messaging.yaml")
            .replace("audit: {}", "audit: { capacity: 1 }"),
    )
    .unwrap();
    let server = Server::start(file.path().to_str().unwrap());
    let addr = server.1;
    call(addr, ADMIN, "", 201);
    for _ in 0..2 {
        call(addr, "POST /instances/1/reports", "{}", 201);
    }
    call(addr, CONTROL, r#"{"advance_ms":5000}"#, 200);
    assert_eq!(
        call(addr, STATUS, "", 200)["copies"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let batch = call(addr, "GET /instances/1/reports", "", 200);
    assert_eq!(batch["1"]["technical"], "ACCEPTED");
    assert_eq!(batch["2"]["technical"], "PENDING");
    assert!(
        call(addr, "GET /admin/v1/instances/1/interactions", "", 200)
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["outcome"] == "message_capacity")
    );
}

#[test]
fn invalid_topology_and_references_fail_before_launch() {
    let source = include_str!("../../examples/reporting-messaging.yaml");
    for invalid in [
        source.replace("version: 4", "version: 3"),
        source.replace("queue: reject", "queue: submit"),
        source.replace("queue: audit", "queue: missing"),
        source.replace("${record.technical}", "${message.body}"),
        source.replace("max_attempts: 3", "max_attempts: 0"),
        source.replace("${message.body}", "${request.body}"),
    ] {
        assert!(business_integration_simulator::load(&invalid).is_err());
    }
}
