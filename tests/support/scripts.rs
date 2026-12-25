use super::{Server, managed::call, workspace::Temp};
use business_integration_simulator::{TransformPolicy, Workspace, WorkspaceOptions};
use serde_json::{Value, json};
use std::{net::SocketAddr, process::Command};

const BASE: &str = "examples/reporting-stateful.yaml";
const CONFIG: &str = "examples/reporting-fees.yaml";
const V1: &str = "examples/fees-v1.bis";
const V2: &str = "examples/fees-v2.bis";
const SOURCE: &str = include_str!("../../examples/fees-v1.bis");
const YAML: &str = include_str!("../../examples/reporting-fees.yaml");
const CREATE: &str = "POST /admin/v1/instances";
const POST: &str = "POST /instances/1/reports";
const DATA: &str = r#"{"currency":"EUR","submitted":"2026-12-24","amount":"100"}"#;
const LIST: &str = "GET /admin/v1/designer/transforms";
const PUT: &str = "PUT /admin/v1/scenarios/reporting-fees";

#[test]
fn script_approval_and_offline_diagnostics() {
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bis"))
            .args(args)
            .output()
            .unwrap()
    };
    for flags in [
        vec!["--check-script", V1, "--validate"],
        vec!["--check-script", V1, "--script", V2],
        vec!["--check-script", V1, "--port", "8080"],
        vec!["--config", BASE, "--validate", "--fixtures", "missing.yaml"],
        vec!["--fixtures", "missing.yaml"],
        vec![
            "--import-openapi",
            "absent",
            "--output",
            "absent",
            "--script",
            V1,
        ],
    ] {
        let error = cli(&flags);
        assert_eq!(error.status.code(), Some(2), "{flags:?}");
        assert!(error.stdout.is_empty());
    }
    let result = cli(&["--check-script", V1, "--fixtures", "examples/fees-v1.yaml"]);
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["passed"], 4);
    let source = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        source.path(),
        "script demo@1\ninput x decimal\noutput fee decimal = env(x)",
    )
    .unwrap();
    let failed = cli(&[
        "--script",
        source.path().to_str().unwrap(),
        "--config",
        BASE,
        "--validate",
    ]);
    assert!(!failed.status.success() && failed.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("line 3"));
    for flags in [
        vec![],
        vec!["--script", V2],
        vec!["--script", V1, "--script", V1],
    ] {
        let result = cli(&[&["--config", CONFIG, "--validate"][..], &flags].concat());
        assert!(!result.status.success() && result.stdout.is_empty());
    }
    let s = Server::with_options(BASE, &["--dashboard"]);
    assert_eq!(call(s.1, LIST, "", 200), json!([]));
    call(s.1, &format!("{PUT}/0"), YAML, 422);
    let mut policy = TransformPolicy::default();
    policy.register_script(SOURCE).unwrap();
    for invalid in [
        "123",
        "{ literal: [{ amount: false }] }",
        "{ upper: [EUR] }",
    ] {
        let doc = YAML.replace("{ get: [body] }", invalid);
        assert!(
            Workspace::validate_with_transforms(
                &doc,
                None,
                false,
                super::transforms::options(),
                false,
                policy.clone()
            )
            .is_err()
        );
    }
}

#[test]
fn script_failure_discards_every_staged_effect() {
    let staged = YAML.replace(
        "          - derive:",
        r#"          - store: { collection: reports, key: "${vars.id}", value: { staged: true } }
          - publish: { exchange: receipts, json: { staged: true } }
          - derive:"#,
    );
    let config = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(config.path(), staged).unwrap();
    let server = Server::with_options(config.path().to_str().unwrap(), &["--script", V1]);
    let a = server.1;
    call(a, CREATE, "", 201);
    assert_eq!(
        call(a, POST, &DATA.replace("100", "0.000001"), 422)["error"],
        "decimal_inexact"
    );
    assert_eq!(call(a, "GET /instances/1/reports", "", 200), json!({}));
    assert_eq!(
        call(a, "GET /admin/v1/instances/1", "", 200)["workflow"]["pending"],
        0
    );
    assert_eq!(
        call(a, "GET /admin/v1/instances/1/messages", "", 200)["copies"],
        json!([])
    );
    assert_eq!(call(a, POST, DATA, 201)["id"], "1");
}

#[test]
fn script_fee_schedule() {
    let server = Server::with_options(CONFIG, &["--script", V1]);
    check(server.1);
}

pub(super) fn check(a: SocketAddr) {
    call(a, CREATE, "", 201);
    for invalid in [
        DATA.replace("2026-12-24", "2026-02-29"),
        DATA.replace("\"100\"", "100"),
        DATA.replace("EUR", &"a".repeat(257)),
        DATA.replace("}", ",\"extra\":1}"),
        "{}".into(),
    ] {
        assert_eq!(
            call(a, POST, &invalid, 422)["error"],
            "invalid_script_input"
        );
    }
    for (n, currency, day, fee, reason) in [
        (1, "EUR", "24", "1", "STANDARD"),
        (2, "EUR", "25", "0", "WAIVED"),
        (3, "USD", "25", "2", "STANDARD"),
        (4, "GBP", "24", "0", "UNSUPPORTED_CURRENCY"),
    ] {
        let quote = json!({"accepted":currency!="GBP","fee":fee,"reason":reason});
        let data = DATA
            .replace("EUR", currency)
            .replace("-24", &format!("-{day}"));
        assert_eq!(
            call(a, POST, &data, 201),
            json!({"id":n.to_string(),"quote":quote})
        );
    }
    call(
        a,
        "POST /admin/v1/instances/1/controls",
        r#"{"advance_ms":5000}"#,
        200,
    );
    let reports = call(a, "GET /instances/1/reports", "", 200);
    assert_eq!(reports["1"]["validation"], "ACCEPTED");
    assert_eq!(reports["4"]["validation"], "REJECTED");
    assert_eq!(
        call(a, "GET /admin/v1/instances/1/messages", "", 200)["copies"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn script_snapshots_are_pinned_to_source_through_recovery() {
    let db = Temp::new("fees");
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), SOURCE).unwrap();
    let start = || {
        Server::with_options(
            BASE,
            &[
                "--database",
                db.path(),
                "--dashboard",
                "--script",
                file.path().to_str().unwrap(),
                "--script",
                V2,
            ],
        )
    };
    let s = start();
    let approved = call(s.1, LIST, "", 200);
    assert_eq!(approved[0]["input"]["fields"]["submitted"], "date");
    assert!(!approved.to_string().contains("0.01"));
    assert!(!approved.to_string().contains(".bis"));
    let v2 = YAML.replace(
        approved[0]["id"].as_str().unwrap(),
        approved[1]["id"].as_str().unwrap(),
    );
    call(s.1, &format!("{PUT}/0"), YAML, 201);
    let launch = |n| json!({"scenario":"reporting-fees","revision":n}).to_string();
    call(s.1, CREATE, &launch(1), 201);
    call(s.1, &format!("{PUT}/1"), &v2, 200);
    call(s.1, CREATE, &launch(2), 201);
    let edited = SOURCE.replace("0.01,", "0.03,");
    std::fs::write(file.path(), &edited).unwrap();
    let compare = |a, id: &str| {
        for (i, fee) in [(1, "1"), (2, "1.5")] {
            let reply = call(a, &format!("POST /instances/{i}/reports"), DATA, 201);
            assert_eq!(reply["id"], id);
            assert_eq!(reply["quote"]["fee"], fee);
        }
    };
    compare(s.1, "1");
    drop(s);
    for source in [None, Some(edited.as_str())] {
        let mut policy = TransformPolicy::default();
        policy
            .register_script(include_str!("../../examples/fees-v2.bis"))
            .unwrap();
        if let Some(text) = source {
            policy.register_script(text).unwrap();
        }
        let result = Workspace::open_with_transforms(
            include_str!("../../examples/reporting-stateful.yaml"),
            None,
            false,
            WorkspaceOptions {
                database: Some(db.path().into()),
                dashboard: true,
                ..super::transforms::options()
            },
            policy,
        );
        assert!(
            result
                .err()
                .unwrap()
                .contains("script missing or source digest mismatch")
        );
    }
    std::fs::write(file.path(), SOURCE).unwrap();
    let s = start();
    compare(s.1, "2");
    for i in [1, 2] {
        call(
            s.1,
            &format!("POST /admin/v1/instances/{i}/controls"),
            r#"{"advance_ms":5000}"#,
            200,
        );
        let reports = call(s.1, &format!("GET /instances/{i}/reports"), "", 200);
        assert_eq!(reports["1"], reports["2"]);
    }
}
