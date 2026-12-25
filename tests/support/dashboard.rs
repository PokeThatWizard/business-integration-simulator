use super::{Server, managed::call, send};
use serde_json::{Value, json};
use std::{net::SocketAddr, process::Command, thread};

const WORKFLOW: &str = "examples/reporting-workflow.yaml";
const API: &str = "examples/reporting.openapi.yaml";
const CREATE: &str = "POST /admin/v1/instances";
const SNAPSHOT: &str = "GET /admin/v1/instances/1/snapshot";
const RESET: &str = "POST /admin/v1/instances/1/reset";

#[test]
fn private_by_default_and_managed_only() {
    let output = Command::new(env!("CARGO_BIN_EXE_bis"))
        .args(["--config", super::EXAMPLE, "--dashboard", "--port", "0"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("requires schema 2, 3, 4 or 5"));
    let headless = Server::start(WORKFLOW);
    call(headless.1, CREATE, "", 201);
    for path in [
        SNAPSHOT,
        "GET /dashboard",
        "GET /dashboard/app.js",
        "GET /dashboard/style.css",
    ] {
        assert_eq!(call(headless.1, path, "", 404)["error"], "route_not_found");
    }

    let server = Server::with_options("examples/reporting-stateful.yaml", &["--dashboard"]);
    let addr = server.1;
    call(addr, CREATE, "", 201);
    let view = call(addr, SNAPSHOT, "", 200);
    assert_eq!(view["manual_events"], json!({}));
    assert!(view["summary"].get("workflow").is_none());
    assert!(view["collections"]["reports"]["sample"].is_string());
    call(addr, "POST /admin/v1/instances/1/snapshot", "", 405);
    call(addr, "POST /dashboard", "", 405);
    call(addr, "GET /dashboard/missing", "", 404);
    call(addr, SNAPSHOT, "{}", 400);
    call(addr, "GET /dashboard", "{}", 400);
    call(addr, "DELETE /admin/v1/instances/1", "", 204);
    assert_eq!(call(addr, SNAPSHOT, "", 404)["error"], "instance_not_found");
}

#[test]
fn dashboard_matches_management_api() {
    let server = Server::with_options(WORKFLOW, &["--dashboard", "--openapi", API]);
    check_dashboard(server.1);
}

pub(super) fn check_dashboard(addr: SocketAddr) {
    for (path, mime) in [
        ("", "text/html"),
        ("/", "text/html"),
        ("/app.js", "text/javascript"),
        ("/style.css", "text/css"),
    ] {
        let response = send(addr, &format!("GET /dashboard{path}"), "", "");
        assert_eq!(response.status, 200);
        assert!(response.headers.contains(mime));
        assert!(response.headers.contains("frame-ancestors 'none'"));
        assert!(response.headers.contains("x-content-type-options: nosniff"));
        assert!(!response.body.is_empty());
    }
    call(addr, CREATE, "", 201);
    call(addr, CREATE, "", 201);
    call(
        addr,
        "POST /instances/1/reports?outcome=hold",
        r#"{"trade":"<script>","parties":2,"large":9007199254740993}"#,
        201,
    );
    let response = send(addr, SNAPSHOT, "", "");
    assert!(response.headers.contains("cache-control: no-store"));
    let view = response.json();
    assert_eq!(view["manual_events"], json!({"accept":"reports"}));
    assert_eq!(
        view["history"],
        call(addr, "GET /admin/v1/instances/1/interactions", "", 200)
    );
    assert_eq!(view["history"][0]["rule"], "hold");
    assert_eq!(
        view["history"][0]["warnings"][0]["location"],
        "header.x-client"
    );
    assert!(!view["history"].to_string().contains("<script>"));
    let record = view["collections"]["reports"]["1"].as_str().unwrap();
    assert!(record.contains("9007199254740993"));
    assert_eq!(view, call(addr, SNAPSHOT, "", 200));
    assert_eq!(
        call(addr, "GET /admin/v1/instances/2/snapshot", "", 200)["collections"],
        json!({"reports":{}})
    );
    call(addr, "GET /instances/1/reports/1?simulate=outage", "", 503);
    for control in [
        r#"{"advance_ms":5000}"#,
        r#"{"trigger":"accept","key":"1"}"#,
    ] {
        call(addr, "POST /admin/v1/instances/1/controls", control, 200);
    }
    let final_view = call(addr, SNAPSHOT, "", 200);
    let report: Value =
        serde_json::from_str(final_view["collections"]["reports"]["1"].as_str().unwrap()).unwrap();
    assert_eq!(report["validation"], "ACCEPTED");
    assert_eq!(
        report,
        call(addr, "GET /instances/1/reports/1", "", 200)["report"]
    );
}

#[test]
fn snapshot_never_mixes_generations() {
    let server = Server::with_options(WORKFLOW, &["--dashboard"]);
    let addr = server.1;
    call(addr, CREATE, "", 201);
    for generation in 0..16 {
        call(addr, "POST /instances/1/reports", "{}", 201);
        let before = call(addr, SNAPSHOT, "", 200);
        let during = thread::scope(|scope| {
            let inspection = scope.spawn(|| call(addr, SNAPSHOT, "", 200));
            call(addr, RESET, "", 200);
            inspection.join().unwrap()
        });
        let after = call(addr, SNAPSHOT, "", 200);
        assert_eq!(before["summary"]["generation"], generation);
        assert_eq!(after["summary"]["generation"], generation + 1);
        assert_eq!(after["history"], before["history"]);
        assert_eq!(after["collections"], json!({"reports":{}}));
        assert_eq!(after["summary"]["workflow"]["pending"], 0);
        assert!(during == before || during == after);
    }
}
