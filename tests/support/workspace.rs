use super::{Server, managed::call, send};
use serde_json::json;
use std::{path::PathBuf, process::Command};

const CONFIG: &str = "examples/reporting-workflow.yaml";
const CREATE: &str = "POST /admin/v1/instances";
const HISTORY: &str = "GET /admin/v1/instances/1/interactions";
const CONTROL: &str = "POST /admin/v1/instances/1/controls";
const RESET: &str = "POST /admin/v1/instances/1/reset";
const SUBMIT: &str = "POST /instances/1/reports";
const POLL: &str = "GET /instances/1/reports/1?simulate=outage";

pub(super) struct Temp(PathBuf);
impl Temp {
    pub(super) fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "bis-{}-{}-{:?}",
            std::process::id(),
            label,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path.join("workspace.sqlite"))
    }
    pub(super) fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
    pub(super) fn rejected(&self, config: &str) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bis"))
            .args(["--config", config, "--database", self.path(), "--port", "0"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(!status.success());
                assert!(child.wait_with_output().unwrap().stdout.is_empty());
                break;
            }
            if start.elapsed() >= super::TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                panic!("unexpected server startup or timeout");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
    }
}

#[test]
fn restart_preserves_pending_order_attempts_records_and_allocators() {
    let db = Temp::new("jobs");
    let start = || {
        Server::with_options(
            CONFIG,
            &[
                "--database",
                db.path(),
                "--openapi",
                "examples/reporting.openapi.yaml",
            ],
        )
    };
    let server = start();
    let a = server.1;
    call(a, CREATE, "", 201);
    for suffix in ["", "?outcome=reject", "?outcome=hold"] {
        call(
            a,
            &format!("{SUBMIT}{suffix}"),
            r#"{"trade":"secret"}"#,
            201,
        );
    }
    call(a, POLL, "", 503);
    call(a, CONTROL, r#"{"advance_ms":4999}"#, 200);
    db.rejected(CONFIG);
    drop(server);
    db.rejected("examples/reporting-stateful.yaml");
    let server = start();
    let a = server.1;
    let summary = call(a, "GET /admin/v1/instances/1", "", 200);
    assert_eq!(
        summary["workflow"],
        json!({"clock":"virtual","now_ms":4999,"pending":5})
    );
    call(a, POLL, "", 200);
    call(a, CONTROL, r#"{"advance_ms":10001}"#, 200);
    let reports = call(a, "GET /instances/1/reports", "", 200);
    assert_eq!(reports["1"]["validation"], "ACCEPTED");
    assert_eq!(reports["2"]["validation"], "REJECTED");
    assert_eq!(reports["3"]["validation"], "PENDING");
    call(a, CONTROL, include_str!("../../examples/release.json"), 200);
    let history = call(a, HISTORY, "", 200);
    assert!(history[0]["warnings"].is_array());
    assert!(!history.to_string().contains("secret"));
    let events: Vec<_> = history
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["method"] == "EVENT")
        .map(|v| (&v["rule"], &v["time_ms"]))
        .collect();
    assert_eq!(
        json!(events),
        json!([
            ["technical", 5000],
            ["technical", 5000],
            ["technical", 5000],
            ["accept", 15000],
            ["reject", 15000],
            ["accept", 15000]
        ])
    );
    assert_eq!(call(a, SUBMIT, "{}", 201)["reference"], "4");
    call(a, RESET, "", 200);
    call(a, CREATE, "", 201);
    call(a, "DELETE /admin/v1/instances/2", "", 204);
    drop(server);
    let server = start();
    let a = server.1;
    assert_eq!(call(a, CREATE, "", 201)["id"], 3);
    let summary = call(a, CONTROL, r#"{"advance_ms":20000}"#, 200);
    assert_eq!(summary["records"], 0);
    assert_eq!(summary["generation"], 1);
    assert_eq!(summary["workflow"]["pending"], 0);
    assert_eq!(call(a, SUBMIT, "{}", 201)["reference"], "1");
    call(a, POLL, "", 503);
}

#[test]
fn revisions_survive_replacement_reset_and_catalog_deletion() {
    let db = Temp::new("catalog");
    let start = || {
        Server::with_options(
            "examples/reporting-stateful.yaml",
            &["--database", db.path(), "--catalog"],
        )
    };
    let server = start();
    let a = server.1;
    let path = "/admin/v1/scenarios/reporting-workflow";
    let document = include_str!("../../examples/reporting-workflow.yaml");
    let replacement = "schema_version: 1\nname: reporting-workflow\nroutes:\n  - method: POST\n    path: /reports\n    rules:\n      - name: offline\n        actions:\n          - respond: {status: 503, json: {offline: true}}";
    let launch = |n| json!({"scenario":"reporting-workflow","revision":n}).to_string();
    call(a, &format!("PUT {path}/0"), "invalid", 422);
    call(
        a,
        "PUT /admin/v1/scenarios/callback/0",
        include_str!("../../examples/webhook.yaml"),
        422,
    );
    assert_eq!(
        call(a, &format!("PUT {path}/0"), document, 201)["revision"],
        1
    );
    call(a, CREATE, &launch(1), 201);
    call(a, &format!("PUT {path}/0"), replacement, 409);
    call(a, &format!("PUT {path}/1"), replacement, 200);
    call(a, CREATE, &launch(1), 409);
    call(a, CREATE, &launch(2), 201);
    call(a, CREATE, "", 201);
    call(a, SUBMIT, "{}", 201);
    call(a, "POST /instances/2/reports", "{}", 503);
    call(a, "POST /instances/3/reports", "{}", 201);
    call(a, &format!("DELETE {path}/1"), "", 409);
    drop(server);
    let server = start();
    let a = server.1;
    assert_eq!(call(a, &format!("GET {path}"), "", 200)["revision"], 2);
    call(a, &format!("DELETE {path}/2"), "", 204);
    drop(server);
    let server = start();
    let a = server.1;
    assert_eq!(call(a, "GET /admin/v1/scenarios", "", 200), json!([]));
    assert_eq!(
        call(a, CONTROL, r#"{"advance_ms":5000}"#, 200)["workflow"]["pending"],
        1
    );
    assert_eq!(call(a, RESET, "", 200)["revision"], 1);
    call(a, SUBMIT, "{}", 201);
    call(a, "POST /admin/v1/instances/2/reset", "", 200);
    call(a, "POST /instances/2/reports", "{}", 503);
    assert_eq!(
        call(a, &format!("PUT {path}/0"), document, 201)["revision"],
        3
    );
}

#[test]
fn retained_downloads_are_ordered_redacted_and_clearable() {
    let db = Temp::new("exports");
    let start = || Server::with_options(CONFIG, &["--database", db.path(), "--history-limit", "2"]);
    let server = start();
    let a = server.1;
    call(a, CREATE, "", 201);
    call(a, SUBMIT, "{}", 201);
    call(a, SUBMIT, r#"{"token":"secret"}"#, 201);
    call(a, RESET, "", 200);
    let response = send(
        a,
        "GET /instances/1/reports/secret?token=secret",
        "X-Key: secret\r\n",
        "",
    );
    assert_eq!(response.status, 404);
    let retained = call(a, &format!("{HISTORY}.json"), "", 200);
    assert_eq!(retained, call(a, HISTORY, "", 200));
    assert_eq!(retained[0]["sequence"], 2);
    assert_eq!(retained[1]["generation"], 1);
    assert!(!retained.to_string().contains("secret"));
    let csv = send(a, &format!("{HISTORY}.csv"), "", "");
    assert!(
        csv.headers
            .contains("attachment; filename=bis-1-interactions.csv")
    );
    assert!(!csv.body.contains("secret"));
    let rows: Vec<_> = csv.body.lines().collect();
    assert_eq!(rows.len(), 3);
    assert!(rows[1].starts_with("\"1-2\","));
    assert!(rows[2].starts_with("\"1-3\","));
    call(a, "DELETE /admin/v1/instances/1/interactions", "", 204);
    drop(server);
    let server = start();
    assert_eq!(call(server.1, HISTORY, "", 200), json!([]));
    call(server.1, SUBMIT, "{}", 201);
    assert_eq!(call(server.1, HISTORY, "", 200)[0]["sequence"], 4);
}

#[test]
fn corrupt_or_incompatible_storage_never_serves() {
    let db = Temp::new("corrupt");
    std::fs::write(&db.0, b"not a database").unwrap();
    db.rejected(CONFIG);
    assert_eq!(std::fs::read(&db.0).unwrap(), b"not a database");
    let server = Server::start(CONFIG);
    call(server.1, "GET /admin/v1/scenarios", "", 404);
}

#[test]
fn full_database_rolls_back_a_submission_and_next_id() {
    let db = Temp::new("full");
    let start = || {
        Server::with_options(
            CONFIG,
            &["--database", db.path(), "--database-limit-mib", "1"],
        )
    };
    let server = start();
    let a = server.1;
    db.rejected(CONFIG);
    call(a, CREATE, "", 201);
    let large = json!({"field":"s".repeat(600_000)}).to_string();
    assert_eq!(call(a, SUBMIT, &large, 201)["reference"], "1");
    assert_eq!(call(a, SUBMIT, &large, 507)["error"], "storage_failed");
    let summary = call(a, "GET /admin/v1/instances/1", "", 200);
    assert_eq!(summary["records"], 1);
    assert_eq!(summary["interactions"], 1);
    assert_eq!(summary["workflow"]["pending"], 2);
    drop(server);
    // A snapshot replacement can need both the old and new pages during commit.
    let server = Server::with_options(
        CONFIG,
        &["--database", db.path(), "--database-limit-mib", "2"],
    );
    assert_eq!(call(server.1, SUBMIT, "{}", 201)["reference"], "2");
}

#[test]
fn catalog_capacity_and_strict_contract_policy() {
    let server = Server::with_options(
        CONFIG,
        &[
            "--catalog",
            "--strict",
            "--openapi",
            "examples/reporting.openapi.yaml",
        ],
    );
    let path = "PUT /admin/v1/scenarios/temporary-outage/0";
    let doc = include_str!("../../examples/outage.yaml");
    call(server.1, path, doc, 422);
    let server = Server::with_options(CONFIG, &["--catalog"]);
    for i in 0..=32 {
        let name = format!("outage-{i}");
        call(
            server.1,
            &format!("PUT /admin/v1/scenarios/{name}/0"),
            &doc.replace("temporary-outage", &name),
            if i < 32 { 201 } else { 409 },
        );
    }
    call(
        server.1,
        "PUT /admin/v1/scenarios/outage-0/1",
        &doc.replace("temporary-outage", "outage-0"),
        200,
    );
}
