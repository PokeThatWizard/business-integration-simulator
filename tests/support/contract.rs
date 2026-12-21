use super::{Server, managed::call, send};
use serde_json::json;
use std::net::SocketAddr;

const API: &str = "examples/reporting.openapi.yaml";
const WORKFLOW: &str = "examples/reporting-workflow.yaml";
const CREATE: &str = "POST /admin/v1/instances";
const HISTORY: &str = "GET /admin/v1/instances/1/interactions";
const SUBMIT: &str = "POST /instances/1/reports";
const VALID: &str = include_str!("../../examples/report.json");
const HEADERS: &str = "X-Client: synthetic\r\nContent-Type: application/json; charset=utf-8\r\n";

#[test]
fn advisory_warnings_preserve_workflows_and_redact_input() {
    let server = Server::with_options(WORKFLOW, &["--openapi", API]);
    let addr = server.1;
    call(addr, CREATE, "", 201);
    call(addr, CREATE, "", 201);
    let response = send(
        addr,
        SUBMIT,
        "Content-Type: application/json\r\n",
        r#"{"private-marker":"sensitive","parties":4}"#,
    );
    assert_eq!(response.status, 201);
    assert_eq!(response.json(), json!({"reference":"1"}));
    let history = call(addr, HISTORY, "", 200);
    assert_eq!(history[0]["rule"], "submit");
    assert_eq!(history[0]["outcome"], "respond");
    assert_eq!(
        history[0]["warnings"],
        json!([
            {"location":"header.x-client","code":"required"},
            {"location":"body.parties","code":"maximum"},
            {"location":"body.trade","code":"required"},
            {"location":"body","code":"additional_property"}
        ])
    );
    assert!(!history.to_string().contains("private-marker"));
    assert!(!history.to_string().contains("sensitive"));
    let summary = call(
        addr,
        "POST /admin/v1/instances/1/controls",
        r#"{"advance_ms":15000}"#,
        200,
    );
    assert_eq!(summary["records"], 1);
    assert_eq!(
        call(addr, "GET /instances/1/reports/1", "", 200)["report"]["validation"],
        "ACCEPTED"
    );
    assert_eq!(
        call(addr, "GET /admin/v1/instances/2/interactions", "", 200),
        json!([])
    );
    let bad = send(addr, SUBMIT, HEADERS, "{");
    assert_eq!(bad.status, 400);
    assert_eq!(bad.json()["error"], "invalid_json");
    let history = call(addr, HISTORY, "", 200);
    assert_eq!(
        history.as_array().unwrap().last().unwrap()["warnings"][0]["code"],
        "invalid_json"
    );
}

#[test]
fn strict_rejection_precedes_counters_ids_and_schedules() {
    let server = Server::with_options(WORKFLOW, &["--openapi", API, "--strict"]);
    check_strict(server.1);
}

pub(super) fn check_strict(addr: SocketAddr) {
    call(addr, CREATE, "", 201);
    let bad = send(addr, SUBMIT, HEADERS, r#"{"trade":false,"parties":0}"#);
    assert_eq!(bad.status, 422);
    assert_eq!(bad.json(), json!({"error":"contract_violation"}));
    let info = call(addr, "GET /admin/v1/instances/1", "", 200);
    assert_eq!(info["records"], 0);
    assert_eq!(info["workflow"]["pending"], 0);
    let response = send(addr, SUBMIT, HEADERS, VALID);
    assert_eq!(response.status, 201);
    assert_eq!(response.json(), json!({"reference":"1"}));
    call(
        addr,
        "GET /instances/1/reports/secret?view=x&view=y",
        "",
        422,
    );
    call(addr, "GET /instances/1/reports/1?view=wrong", "", 422);
    call(addr, "GET /instances/1/reports/1?simulate=outage", "", 503);
    call(addr, "GET /instances/1/reports/1?view=full", "", 200);
    let history = call(addr, HISTORY, "", 200);
    assert!(history[0]["rule"].is_null());
    assert_eq!(history[0]["outcome"], "contract_violation");
    assert_eq!(history[0]["warnings"][0]["code"], "minimum");
    assert_eq!(history[0]["warnings"][1]["code"], "type");
    assert!(history[1].get("warnings").is_none());
    assert_eq!(
        history[2]["warnings"],
        json!([
            {"location":"path.reference","code":"type"},
            {"location":"query.view","code":"invalid_parameter"}
        ])
    );
    assert!(!history.to_string().contains("secret"));
    assert_eq!(history[3]["warnings"][0]["code"], "enum");
    assert_eq!(history[4]["rule"], "first-poll-outage");
    assert!(history[5].get("warnings").is_none());
}

#[test]
fn generated_behavior_and_contract_can_evolve_independently() {
    let source = include_str!("../../examples/reporting.openapi.yaml");
    let scaffold = business_integration_simulator::import_openapi(source).unwrap();
    let mut doc: serde_json::Value = serde_json::from_str(&scaffold).unwrap();
    let path = std::env::temp_dir().join(format!("bis-edited-{}.json", std::process::id()));
    let file = path.to_str().unwrap();
    let mut output = std::fs::File::create_new(&path).unwrap();
    serde_json::to_writer(&mut output, &doc).unwrap();
    drop(output);
    let server = Server::start(file);
    check_imported(server.1);
    doc["routes"][1]["rules"][0]["actions"][0]["respond"] =
        json!({"status":202,"json":{"custom":true}});
    doc["contract"]["components"]["schemas"]["Submission"]["properties"]["parties"]["maximum"] =
        json!(1);
    std::fs::write(&path, doc.to_string()).unwrap();
    let strict = Server::with_options(file, &["--strict"]);
    call(strict.1, CREATE, "", 201);
    assert_eq!(send(strict.1, SUBMIT, HEADERS, VALID).status, 422);
    let updated = Server::with_options(file, &["--strict", "--openapi", API]);
    call(updated.1, CREATE, "", 201);
    let custom = send(updated.1, SUBMIT, HEADERS, VALID);
    assert_eq!(custom.status, 202);
    assert_eq!(custom.json(), json!({"custom":true}));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), doc.to_string());
    std::fs::remove_file(path).unwrap();
}

pub(super) fn check_imported(addr: SocketAddr) {
    call(addr, CREATE, "", 201);
    assert_eq!(send(addr, SUBMIT, HEADERS, VALID).status, 201);
    for (headers, body, code) in [
        (HEADERS, "", "required"),
        (HEADERS, "{", "invalid_json"),
        ("X-Client: test\r\n", VALID, "media_type"),
        (
            "X-Client: a\r\nX-Client: b\r\nContent-Type: application/json\r\n",
            VALID,
            "invalid_parameter",
        ),
    ] {
        let response = send(addr, SUBMIT, headers, body);
        assert_eq!(response.status, 201);
        assert_eq!(response.json(), json!({"reference":"1"}));
        let history = call(addr, HISTORY, "", 200);
        assert!(history[0].get("warnings").is_none());
        let entry = history.as_array().unwrap().last().unwrap();
        assert_eq!(entry["rule"], "submitReport");
        assert_eq!(entry["warnings"][0]["code"], code);
    }
    assert_eq!(
        call(addr, "GET /instances/1/reports/1", "", 200)["report"]["technical"],
        "PENDING"
    );
}
