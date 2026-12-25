use super::{Server, managed::call, workspace::Temp};
use business_integration_simulator::{TransformPolicy, Workspace, WorkspaceOptions};
use serde_json::{Value, json};
use std::{net::SocketAddr, process::Command};

const CONFIG: &str = "examples/reporting-references.yaml";
const YAML: &str = include_str!("../../examples/reporting-references.yaml");
const CREATE: &str = "POST /admin/v1/instances";
const POST: &str = "POST /instances/1/reports";
const DATA: &str = r#"{"reference":"BG2026122500012345"}"#;
const V1: &str = "fixed_reference@1";
const V2: &str = "fixed_reference@2";
const BASE: &str = "examples/reporting-stateful.yaml";
const PUT: &str = "PUT /admin/v1/scenarios/reporting-references";

pub(super) fn options() -> WorkspaceOptions {
    WorkspaceOptions {
        shared: None,
        database: None,
        database_limit_mib: 512,
        history_limit: 256,
        history_ttl_seconds: None,
        dashboard: false,
        catalog: false,
        catalog_webhooks: false,
    }
}

#[test]
fn explicit_operator_and_scenario_approval() {
    let list = Command::new(env!("CARGO_BIN_EXE_bis"))
        .arg("--list-transforms")
        .output()
        .unwrap();
    assert!(list.status.success());
    let contracts: Value = serde_json::from_slice(&list.stdout).unwrap();
    assert_eq!(contracts[1]["output"]["sequence"], "integer");
    assert_eq!(contracts[2]["output"]["sequence"], "string");
    assert_eq!(contracts[0]["id"], "date_ymd@1");
    assert!(business_integration_simulator::load(YAML).is_err());
    for ids in [
        vec![V1, V1],
        vec!["fixed_reference"],
        vec!["fixed_reference@3"],
    ] {
        assert!(
            TransformPolicy::new(&ids.into_iter().map(String::from).collect::<Vec<_>>()).is_err()
        );
    }
    let validate = |doc: &str| {
        Workspace::validate_with_transforms(
            doc,
            None,
            false,
            options(),
            false,
            TransformPolicy::new(&[V1.into()]).unwrap(),
        )
    };
    validate(YAML).unwrap();
    for doc in [
        YAML.replace("schema_version: 5", "schema_version: 4"),
        YAML.replace("decode: fixed_reference@1", ""),
        YAML.replace(
            "decode: fixed_reference@1",
            "decode: fixed_reference@1, unused: date_ymd@1",
        ),
        YAML.replace("decode: fixed_reference@1", "bad.name: fixed_reference@1"),
        YAML.replace(V1, V2),
        YAML.replace(V1, "fixed_reference@latest"),
        YAML.replace(
            "{ get: [body, reference] }",
            "{ if: [true, { get: [body, reference] }, 123] }",
        ),
        YAML.replace("{ get: [body, reference] }", "{ literal: [false] }"),
        YAML.replace(
            "{ get: [body, reference] }",
            "{ transform: [decode, { get: [body, reference] }] }",
        ),
        YAML.replace("{ get: [body, reference] }", "bad"),
        YAML.replace(
            "{ get: [body, reference] }",
            "{ if: [true, ok, { transform: [missing, ok] }] }",
        ),
    ] {
        assert!(validate(&doc).is_err(), "{doc}");
    }
    let s = Server::with_options(BASE, &["--dashboard", "--allow-transform", V2]);
    let approved = call(s.1, "GET /admin/v1/designer/transforms", "", 200);
    assert_eq!(approved, json!([contracts[2]]));
    call(s.1, "POST /admin/v1/designer/validate", YAML, 422);
    call(s.1, &format!("{PUT}/0"), YAML, 422);
    call(s.1, &format!("{PUT}/0"), &YAML.replace(V1, V2), 201);
}

#[test]
fn transform_failure_and_business_rejection() {
    let s = Server::with_options(CONFIG, &["--allow-transform", V1]);
    check(s.1);
}

pub(super) fn check(a: SocketAddr) {
    call(a, CREATE, "", 201);
    for (input, code) in [
        (json!(7), "transform_input_type"),
        (json!("BG2026022900012345"), "invalid_transform_input"),
    ] {
        assert_eq!(
            call(a, POST, &json!({"reference":input}).to_string(), 422)["error"],
            code
        );
    }
    assert_eq!(call(a, "GET /instances/1/reports", "", 200), json!({}));
    assert_eq!(
        call(a, "GET /admin/v1/instances/1", "", 200)["workflow"]["pending"],
        0
    );
    assert_eq!(
        call(a, POST, DATA, 201),
        json!({"id":"1","decoded":{"country":"BG","date":"2026-12-25","sequence":12345}})
    );
    assert_eq!(call(a, POST, &DATA.replace("BG", "FR"), 201)["id"], "2");
    call(
        a,
        "POST /admin/v1/instances/1/controls",
        r#"{"advance_ms":5000}"#,
        200,
    );
    let reports = call(a, "GET /instances/1/reports", "", 200);
    assert_eq!(reports["1"]["validation"], "ACCEPTED");
    assert_eq!(reports["2"]["validation"], "REJECTED");
    assert_eq!(
        call(a, "GET /admin/v1/instances/1/messages", "", 200)["copies"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    call(
        a,
        "POST /admin/v1/instances/1/verify",
        r#"{"expectations":[{"expr":{"transform":["decode","BG2026122500012345"]}}]}"#,
        400,
    );
}

#[test]
fn pinned_versions_survive_replacement_and_recovery() {
    let db = Temp::new("transforms");
    let start = || {
        Server::with_options(
            BASE,
            &[
                "--database",
                db.path(),
                "--catalog",
                "--allow-transform",
                V1,
                "--allow-transform",
                V2,
            ],
        )
    };
    let s = start();
    let other = YAML.replace("reporting-references", "second-client");
    call(s.1, "PUT /admin/v1/scenarios/second-client/0", &other, 201);
    call(
        s.1,
        CREATE,
        r#"{"scenario":"second-client","revision":1}"#,
        201,
    );
    call(s.1, "DELETE /admin/v1/scenarios/second-client/1", "", 204);
    call(s.1, &format!("{PUT}/0"), YAML, 201);
    let launch = |n| json!({"scenario":"reporting-references","revision":n}).to_string();
    call(s.1, CREATE, &launch(2), 201);
    call(s.1, &format!("{PUT}/2"), &YAML.replace(V1, V2), 200);
    call(s.1, CREATE, &launch(3), 201);
    let submit = |a, id: &str| {
        for (instance, sequence) in [(1, json!(12345)), (2, json!(12345)), (3, json!("00012345"))] {
            let reply = call(a, &format!("POST /instances/{instance}/reports"), DATA, 201);
            assert_eq!(
                reply,
                json!({"id":id,"decoded":{"country":"BG","date":"2026-12-25","sequence":sequence}})
            );
        }
    };
    submit(s.1, "1");
    drop(s);
    // Only the active instances require v1. The catalog requires v2.
    for (approved, missing) in [(V1, V2), (V2, V1)] {
        let result = Workspace::open_with_transforms(
            include_str!("../../examples/reporting-stateful.yaml"),
            None,
            false,
            WorkspaceOptions {
                database: Some(db.path().into()),
                catalog: true,
                ..options()
            },
            TransformPolicy::new(&[approved.into()]).unwrap(),
        );
        assert!(result.err().unwrap().contains(missing));
    }
    let backup = Temp::new("transform-backup");
    let copy = Command::new(env!("CARGO_BIN_EXE_bis"))
        .args([
            "--config",
            BASE,
            "--database",
            db.path(),
            "--backup-to",
            backup.path(),
            "--allow-transform",
            V1,
            "--allow-transform",
            V2,
        ])
        .output()
        .unwrap();
    assert!(
        copy.status.success(),
        "{}",
        String::from_utf8_lossy(&copy.stderr)
    );
    let s = start();
    submit(s.1, "2");
}
