use super::{MAX_BYTES, Server, managed::call, send, workflow};
use serde_json::{Value, json};
use std::{fs, io::Write, net::SocketAddr};

const CONFIG: &str = "examples/reporting-workflow.yaml";
const VALIDATE: &str = "POST /admin/v1/designer/validate";
const TEMPLATE: &str = "GET /admin/v1/designer/templates/reporting";

#[test]
fn separate_from_live_instances() {
    let headless = Server::start(CONFIG);
    for path in ["GET /dashboard/designer", TEMPLATE, VALIDATE] {
        assert_eq!(call(headless.1, path, "", 404)["error"], "route_not_found");
    }
    let server = Server::with_options(CONFIG, &["--dashboard"]);
    let addr = server.1;
    call(addr, "POST /admin/v1/instances", "", 201);
    let inspect = || call(addr, "GET /admin/v1/instances/1/snapshot", "", 200);
    let before = inspect();
    check_designer(addr);
    assert_eq!(inspect(), before);
    call(addr, "GET /admin/v1/designer/validate", "", 405);
    call(
        addr,
        "GET /admin/v1/designer/templates/../reporting",
        "",
        404,
    );
    call(addr, TEMPLATE, "{}", 400);
    call(addr, VALIDATE, &"x".repeat(MAX_BYTES + 1), 413);
}

pub(super) fn check_designer(addr: SocketAddr) {
    for suffix in ["", ".js", ".css"] {
        let response = send(addr, &format!("GET /dashboard/designer{suffix}"), "", "");
        assert_eq!(response.status, 200);
        assert!(response.headers.contains("cache-control: no-store"));
        assert!(response.headers.contains("frame-ancestors 'none'"));
    }
    for name in [
        "static",
        "stateful",
        "async",
        "messaging",
        "rules",
        "reporting",
        "outage",
        "webhook",
        "resilience",
    ] {
        let path = format!("GET /admin/v1/designer/templates/{name}");
        let original = call(addr, &path, "", 200);
        let text = original["document"].as_str().unwrap();
        assert_eq!(call(addr, VALIDATE, text, 200), original);
        let mut edited: Value = serde_json::from_str(text).unwrap();
        edited["name"] = json!("edited");
        let copy = call(addr, VALIDATE, &edited.to_string(), 200);
        assert_ne!(copy, original);
        assert_eq!(call(addr, &path, "", 200), original);
    }
    let imported = call(
        addr,
        "POST /admin/v1/designer/openapi",
        include_str!("../../examples/reporting.openapi.yaml"),
        200,
    );
    let doc = imported["document"].as_str().unwrap();
    assert_eq!(call(addr, VALIDATE, doc, 200), imported);
    assert!(doc.contains("submitReport"));
}

#[test]
fn invalid_designs_and_data_loss_are_refused() {
    let server = Server::with_options(CONFIG, &["--dashboard"]);
    let input = include_str!("../../examples/reporting-workflow.yaml");
    for (body, reason) in [
        (format!("{input}\nfuture: false"), "unknown field"),
        (format!("{input}\nname: duplicate"), "duplicate mapping key"),
        (
            input.replacen("status: 201", "status: 201, headers: {}", 1),
            "unknown field",
        ),
        (
            input.replacen("after_ms: 5000", "after_ms: 0", 1),
            "after_ms",
        ),
        (
            input.replacen("event: technical", "event: absent", 1),
            "event",
        ),
        (
            input.replacen("method: POST", "method: GET", 1),
            "duplicate route",
        ),
    ] {
        let response = call(server.1, VALIDATE, &body, 422);
        assert_eq!(response["error"], "invalid_document");
        assert!(
            response["message"].as_str().unwrap().contains(reason),
            "{response}"
        );
        assert!(response.get("document").is_none());
    }
    let ambiguous = r#"{"schema_version":1,"name":"test","routes":[{"method":"GET","path":"/","rules":[{"name":"first","actions":[{"respond":{"status":200,"json":[1.0,9007199254740993,null]}}]},{"name":"second","actions":[{"respond":{"status":204}}]}]}]}"#;
    let result = call(server.1, VALIDATE, ambiguous, 200);
    assert!(
        result["warnings"][0]
            .as_str()
            .unwrap()
            .contains("first shadows second")
    );
    assert!(
        result["document"]
            .as_str()
            .unwrap()
            .contains("[1.0,9007199254740993,null]")
    );
}

#[test]
fn exported_workflow_replays_the_same_decisions_and_events() {
    let original = Server::with_options(CONFIG, &["--dashboard"]);
    let export = call(original.1, TEMPLATE, "", 200);
    assert_eq!(
        export,
        call(
            original.1,
            VALIDATE,
            include_str!("../../examples/reporting-workflow.yaml"),
            200
        )
    );
    let path = std::env::temp_dir().join(format!("bis-design-{}.json", std::process::id()));
    let mut file = fs::File::create_new(&path).unwrap();
    file.write_all(export["document"].as_str().unwrap().as_bytes())
        .unwrap();
    drop(file);
    let replay = Server::start(path.to_str().unwrap());
    fs::remove_file(path).unwrap();

    let run = |addr| {
        workflow::check_workflows(addr);
        let mut history = call(addr, "GET /admin/v1/instances/1/interactions", "", 200);
        for entry in history.as_array_mut().unwrap() {
            entry.as_object_mut().unwrap().remove("timestamp_ms");
        }
        history
    };
    assert_eq!(run(original.1), run(replay.1));
}
