use super::{Server, managed::call, workspace::Temp};
use serde_json::{Value, json};
use std::net::SocketAddr;

const CONFIG: &str = "examples/reporting-rules.yaml";
const YAML: &str = include_str!("../../examples/reporting-rules.yaml");
const TRADE: &str = include_str!("../../examples/trade.json");
const CREATE: &str = "POST /admin/v1/instances";
const POST: &str = "POST /instances/1/reports";
const POLL: &str = "GET /instances/1/reports/1";
const ADVANCE: &str = "POST /admin/v1/instances/1/controls";
const MESSAGES: &str = "GET /admin/v1/instances/1/messages";
const VERIFY: &str = "POST /admin/v1/instances/1/verify";
fn advance(a: SocketAddr, ms: u64) {
    call(a, ADVANCE, &json!({"advance_ms":ms}).to_string(), 200);
}
fn copies(a: SocketAddr) -> usize {
    call(a, MESSAGES, "", 200)["copies"]
        .as_array()
        .unwrap()
        .len()
}
fn custom(text: &str) -> Server {
    let f = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f.path(), text).unwrap();
    Server::start(f.path().to_str().unwrap())
}

#[test]
fn reporting_rules() {
    let s = Server::start(CONFIG);
    check(s.1);
}

pub(super) fn check(a: SocketAddr) {
    call(a, CREATE, "", 201);
    assert_eq!(call(a, POST, TRADE, 201), json!({"reference":"1"}));
    assert_eq!(
        call(a, POST, &TRADE.replace("trade-42", " TRADE-42 "), 200),
        json!({"reference":"1"})
    );
    let verify = |expr: Value, status| {
        call(
            a,
            VERIFY,
            &json!({"expectations":[{"method":"POST","expr":expr},{"method":"POST","status":200}]})
                .to_string(),
            status,
        )
    };
    assert_eq!(
        verify(json!({"eq":[{"get":["entry","status"]},201]}), 200)["passed"],
        true
    );
    assert_eq!(
        verify(json!({"lt":[{"get":["entry","status"]},200]}), 200)["reason"],
        "expr"
    );
    assert_eq!(
        verify(json!({"get":["entry","body"]}), 409)["error"],
        "insufficient_evidence"
    );
    verify(json!({"now_ms":[]}), 400);
    let poll = || call(a, POLL, "", 200);
    assert_eq!(poll()["report"]["technical"], "PENDING");
    advance(a, 5000);
    assert_eq!(poll()["report"]["technical"], "ACCEPTED");
    assert_eq!(copies(a), 2);
    advance(a, 9999);
    assert_eq!(poll()["report"]["validation"], "PENDING");
    advance(a, 1);
    let rejected = poll();
    assert_eq!(rejected["correction_required"], true);
    assert_eq!(rejected["report"]["amount"], "0.3");
    assert_eq!(rejected["report"]["reason"], "PARTY_COUNT_MISMATCH");
    assert_eq!(rejected["report"]["checked_ms"], 15000);
    assert_eq!(copies(a), 4);
    let mut corrected: Value = serde_json::from_str(TRADE).unwrap();
    corrected["parties"] = json!(["A", "B"]);
    corrected["trade_id"] = json!("trade-43");
    corrected["opaque"] = json!({"$expr":{"div":["1","0"]}});
    assert_eq!(call(a, POST, &corrected.to_string(), 201)["reference"], "2");
    advance(a, 15000);
    let accepted = call(a, "GET /instances/1/reports/2", "", 200);
    assert_eq!(accepted["report"]["trade"], corrected);
    assert_eq!(accepted["report"]["checked_ms"], 30000);
    assert_eq!(accepted["report"]["validation"], "ACCEPTED");
    assert_eq!(accepted["report"]["reason"], Value::Null);
    assert_eq!(accepted["correction_required"], false);
    assert_eq!(poll(), rejected);
    call(a, CREATE, "", 201);
    assert_eq!(
        call(a, "POST /instances/2/reports", TRADE, 201)["reference"],
        "1"
    );
}

#[test]
fn fail_closed_and_rollback_after_publication() {
    let text=YAML.replace(r#"          - respond: { status: 201, json: { reference: "${vars.id}" } }"#,r#"          - publish: { exchange: receipts, json: { staged: true } }
          - respond:
              status: 201
              json:
                reference: { $expr: { unique: [{ find: [reports, [external], { get: [vars, external] }] }] } }
                proof: { $expr: { div: ["1", { get: [body, divisor] }] } }"#);
    let server = custom(&text);
    let a = server.1;
    call(a, CREATE, "", 201);
    assert_eq!(call(a, POST, "{}", 422)["error"], "expression_missing");
    assert_eq!(
        call(a, POST, &TRADE.replace("\"0.10\"", "0.1"), 422)["error"],
        "expression_type"
    );
    let mut bad: Value = serde_json::from_str(TRADE).unwrap();
    bad["divisor"] = json!("0");
    assert_eq!(
        call(a, POST, &bad.to_string(), 422)["error"],
        "division_by_zero"
    );
    advance(a, 15000);
    assert_eq!(call(a, "GET /instances/1/reports", "", 200), json!({}));
    assert_eq!(copies(a), 0);
    let history = call(a, "GET /admin/v1/instances/1/interactions", "", 200);
    assert!(
        history
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["method"] != "EVENT")
    );
    bad["divisor"] = json!("2");
    assert_eq!(
        call(a, POST, &bad.to_string(), 201),
        json!({"reference":"1","proof":"0.5"})
    );
    assert_eq!(copies(a), 2);
}

#[test]
fn receipt_error_leaves_technical_acceptance_intact() {
    let server = custom(&YAML.replace("get: [record, amount]", "div: ['1', '0']"));
    let a = server.1;
    call(a, CREATE, "", 201);
    call(a, POST, TRADE, 201);
    advance(a, 15000);
    assert_eq!(copies(a), 2);
    let row = call(a, POLL, "", 200);
    assert_eq!(row["report"]["technical"], "ACCEPTED");
    assert_eq!(row["report"]["validation"], "PENDING");
    let history = call(a, "GET /admin/v1/instances/1/interactions", "", 200);
    assert!(
        history
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["outcome"] == "division_by_zero")
    );
}

#[test]
fn catalog_round_trip_and_restart() {
    let db = Temp::new("rules");
    let start = || {
        Server::with_options(
            CONFIG,
            &["--catalog", "--database", db.path(), "--dashboard"],
        )
    };
    let s = start();
    let a = s.1;
    let doc = call(a, "GET /admin/v1/designer/templates/rules", "", 200);
    let exported = doc["document"].as_str().unwrap();
    call(
        a,
        "PUT /admin/v1/scenarios/reporting-rules/0",
        exported,
        201,
    );
    let launch = r#"{"scenario":"reporting-rules","revision":1}"#;
    call(a, CREATE, launch, 201);
    call(a, POST, TRADE, 201);
    advance(a, 5000);
    drop(s);
    let s = start();
    let a = s.1;
    advance(a, 10000);
    assert_eq!(call(a, POST, TRADE, 200)["reference"], "1");
    let report = call(a, POLL, "", 200);
    assert_eq!(report["report"]["checked_ms"], 15000);
    assert_eq!(report["report"]["amount"], "0.3");
    call(a, CREATE, launch, 201);
    call(a, "POST /instances/2/reports", TRADE, 201);
    call(
        a,
        "POST /admin/v1/instances/2/controls",
        r#"{"advance_ms":15000}"#,
        200,
    );
    assert_eq!(call(a, "GET /instances/2/reports/1", "", 200), report);
}

#[test]
fn reject_invalid_expressions_at_load() {
    for (before, after) in [
        ("get: [record, amount]", "get: [body, amount]"),
        ("get: [body, price]", "get: [vars, future]"),
        ("get: [body, price]", "unknown: []"),
        ("get: [body, price]", "add: [1]"),
        ("find: [reports", "find: [other"),
        ("schema_version: 5", "schema_version: 4"),
    ] {
        assert!(
            business_integration_simulator::load(&YAML.replace(before, after)).is_err(),
            "{after}"
        );
    }
}

#[test]
fn scans_share_budget_across_selection_and_actions() {
    let initial: serde_json::Map<String, Value> = (0..700)
        .map(|i| (format!("seed{i}"), json!({"external":"SEED"})))
        .collect();
    let config = YAML
        .replace(
            "reports: {}",
            &format!("reports: {}", Value::Object(initial)),
        )
        .replace(
            "          - generate_id: { as: id }",
            r#"          - generate_id: { as: id }
          - derive: { as: a, expr: { find: [reports, [external], never] } }
          - derive: { as: b, expr: { find: [reports, [external], never] } }"#,
        );
    let server = custom(&config);
    let a = server.1;
    call(a, CREATE, "", 201);
    assert_eq!(call(a, POST, TRADE, 422)["error"], "expression_limit");
    assert_eq!(
        call(a, "GET /instances/1/reports", "", 200)
            .as_object()
            .unwrap()
            .len(),
        700
    );
    assert_eq!(
        call(a, POST, &TRADE.replace("trade-42", "seed"), 422)["error"],
        "ambiguous_match"
    );
}

#[test]
fn schema_four_preserves_literal_expression_objects() {
    let text = include_str!("../../examples/reporting-messaging.yaml").replace(
        "json: { reference: \"${vars.id}\" }",
        "json: { $expr: { div: ['1', '0'] } }",
    );
    let server = custom(&text);
    call(server.1, CREATE, "", 201);
    assert_eq!(
        call(server.1, POST, TRADE, 201),
        json!({"$expr":{"div":["1","0"]}})
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webhook_receives_derived_fields_after_validation() {
    use axum::{Router, body::Bytes, routing::post};
    use tokio::{net::TcpListener, sync::mpsc, time::timeout};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = listener.local_addr().unwrap();
    let (tx, mut rx) = mpsc::channel(1);
    let receiver = Router::new().route(
        "/notify",
        post(move |body: Bytes| async move {
            tx.send(serde_json::from_slice::<Value>(&body).unwrap())
                .await
                .unwrap();
        }),
    );
    tokio::spawn(async move { axum::serve(listener, receiver).await.unwrap() });
    let hook = format!("    validate:\n      webhook: http://{target}/notify\n");
    let payload =
        "      webhook_data: { result: { $expr: { lower: [{ get: [record, validation] }] } } }";
    let config = YAML.replace("    validate:", &(hook + payload));
    let server = custom(&config);
    call(server.1, CREATE, "", 201);
    call(server.1, POST, TRADE, 201);
    advance(server.1, 15000);
    let notice = timeout(super::TIMEOUT, rx.recv()).await.unwrap().unwrap();
    assert_eq!(notice["data"], json!({"result":"rejected"}));
    assert_eq!(notice["time_ms"], 15000);
}
