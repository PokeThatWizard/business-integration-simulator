use business_integration_simulator::{import_openapi, load};
use serde_json::{Value, json};
use std::process::Command;

const SPEC: &str = include_str!("../examples/reporting.openapi.yaml");

#[test]
fn scaffold_is_deterministic_runnable_and_editable() {
    let result = import_openapi(SPEC).unwrap();
    assert_eq!(result, import_openapi(SPEC).unwrap());
    load(&result).unwrap();
    let mut doc: Value = serde_json::from_str(&result).unwrap();
    let routes = doc["routes"].as_array().unwrap();
    assert_eq!(routes.len(), 3);
    assert_eq!(routes[2]["path"], "/reports/{id}");
    assert_eq!(
        routes[2]["rules"][0]["actions"][0]["respond"]["json"]["report"]["technical"],
        "PENDING"
    );
    assert_eq!(
        doc["contract"]["components"]["schemas"]["Submission"]["required"],
        json!(["trade", "parties"])
    );
    assert_eq!(
        doc["contract"]["paths"]["/reports"]["post"]["requestBody"]["content"]["application/json"]
            ["example"]["parties"],
        2
    );
    doc["routes"][1]["rules"][0]["actions"][0]["respond"] = json!({"status":202});
    load(&doc.to_string()).unwrap();
}

#[test]
fn importer_creates_once_and_never_overwrites_a_custom_file() {
    let dir = std::env::temp_dir().join(format!("bis-import-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("scenario.json");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_bis"))
            .args([
                "--import-openapi",
                "examples/reporting.openapi.yaml",
                "--output",
            ])
            .arg(&path)
            .output()
            .unwrap()
    };
    let out = run();
    assert!(out.status.success(), "{:?}", out.stderr);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        import_openapi(SPEC).unwrap()
    );
    std::fs::write(&path, "my custom behavior").unwrap();
    assert!(!run().status.success());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "my custom behavior"
    );
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn rejects_broken_or_unsupported_contracts_before_writing() {
    for (from, to, cause) in [
        ("openapi: 3.0.4", "openapi: 2.0.0", "3.0.x"),
        ("in: header", "in: cookie", "parameters"),
        ("get:", "head:", "unsupported path"),
        ("required: true", "required: false", "path parameter"),
        (
            "operationId: listReports",
            "operationId: submitReport",
            "duplicate operationId",
        ),
        ("maximum: 2", "maximum: 0", "minimum exceeds"),
        ("minLength: 1", "pattern: .*", "unsupported field"),
        ("[trade, parties]", "[missing]", "required property"),
        (
            "type: integer, minimum: 1",
            "type: unknown",
            "unsupported schema type",
        ),
        (
            "#/components/schemas/Submission",
            "../elsewhere.yaml",
            "local component",
        ),
        (
            "#/components/schemas/Submission",
            "https://example.invalid/s",
            "local component",
        ),
        (
            "#/components/schemas/Submission",
            "#/components/schemas/Missing",
            "unresolved",
        ),
        (
            "trade: { type: string, minLength: 1 }",
            "trade: { $ref: '#/components/schemas/Submission' }",
            "possible cycle",
        ),
        (
            "example: { reference: \"1\" }",
            "example: { reference: '${request.body}' }",
            "template syntax",
        ),
        (
            "/reports/{reference}",
            "/reports/{reference}/status/{reference}",
            "unsupported path",
        ),
        ("enum: [brief, full]", "enum: []", "enum"),
        ("[trade, parties]", "[trade, trade]", "duplicate"),
    ] {
        let text = SPEC.replace(from, to);
        assert_ne!(text, SPEC);
        let err = import_openapi(&text).unwrap_err();
        assert!(err.contains(cause), "{to}: {err}");
    }
    let overlap=SPEC.replace("components:", "  /reports/latest:\n    get:\n      responses: { '200': { description: ok } }\ncomponents:");
    // v0.8 allows a literal to specialize an overlapping template.
    import_openapi(&overlap).unwrap();
    let missing = std::env::temp_dir().join(format!("bis-broken-{}.json", std::process::id()));
    assert!(!missing.exists());
    let out = Command::new(env!("CARGO_BIN_EXE_bis"))
        .args([
            "--import-openapi",
            "tests/fixtures/duplicate.yaml",
            "--output",
        ])
        .arg(&missing)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(!missing.exists());
}

#[test]
fn json_components_operation_overrides_and_response_selection() {
    let doc = json!({
        "openapi":"3.1.1","info":{"title":"items","version":"1"},
        "components":{
            "parameters":{"view":{"in":"query","name":"view","required":true,"schema":{"type":"string"}}},
            "responses":{"saved":{"description":"saved","content":{"application/json":{"schema":{"$ref":"#/components/schemas/Id"}}}}},
            "schemas":{"Id":{"type":"integer","examples":[12]}}
        },
        "paths":{"/items":{
            "parameters":[{"$ref":"#/components/parameters/view"}],
            "post":{"parameters":[{"name":"view","in":"query","schema":{"type":"integer"}}],
              "responses":{"default":{"description":"fallback"},"400":{"description":"failure"},"201":{"$ref":"#/components/responses/saved"}}},
            "delete":{"responses":{"204":{"description":"removed"}}}
        }}
    });
    let text = import_openapi(&doc.to_string()).unwrap();
    let result: Value = serde_json::from_str(&text).unwrap();
    let reply = |i: usize| result["routes"][i]["rules"][0]["actions"][0]["respond"].clone();
    assert_eq!(reply(0), json!({"status":204}));
    assert_eq!(reply(1), json!({"status":201,"json":12}));
    let mut bad = doc;
    bad["paths"]["/items"]["post"]["parameters"] =
        json!([{"$ref":"#/components/parameters/view"},{"$ref":"#/components/parameters/view"}]);
    assert!(
        import_openapi(&bad.to_string())
            .unwrap_err()
            .contains("duplicate parameter")
    );
}

#[test]
fn contract_flags_fail_before_binding_when_history_or_source_is_missing() {
    use business_integration_simulator::load_with_contract;
    assert!(
        load_with_contract(
            include_str!("../examples/reporting.yaml"),
            Some(SPEC),
            false
        )
        .is_err()
    );
    assert!(
        load_with_contract(
            include_str!("../examples/reporting-workflow.yaml"),
            None,
            true
        )
        .is_err()
    );
    let out = Command::new(env!("CARGO_BIN_EXE_bis"))
        .args([
            "--strict",
            "--config",
            "examples/reporting-workflow.yaml",
            "--bind",
            "192.0.2.1",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--strict requires"));
}

#[test]
fn refresh_keeps_edited_actions_and_checks_the_new_contract_before_writing() {
    let output = std::env::temp_dir().join(format!("bis-refresh-{}.json", std::process::id()));
    let refresh = |contract: &str| {
        Command::new(env!("CARGO_BIN_EXE_bis"))
            .args([
                "--config",
                "examples/reporting-workflow.yaml",
                "--update-openapi",
                contract,
                "--output",
            ])
            .arg(&output)
            .output()
            .unwrap()
    };
    assert!(!refresh("examples/verify.json").status.success());
    assert!(!output.exists());
    let result = refresh("examples/reporting.openapi.yaml");
    assert!(result.status.success(), "{:?}", result.stderr);
    let text = std::fs::read_to_string(&output).unwrap();
    load(&text).unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(doc["routes"][0]["rules"][1]["name"], "hold");
    assert_eq!(
        doc["routes"][0]["rules"][1]["actions"][2]["schedule"]["after_ms"],
        5000
    );
    assert_eq!(doc["contract"]["openapi"], "3.0.4");
    assert!(!refresh("examples/reporting.openapi.yaml").status.success());
    assert_eq!(std::fs::read_to_string(&output).unwrap(), text);
    std::fs::remove_file(output).unwrap();
}

#[test]
fn multiple_path_parameters_and_response_schema_validation_are_opt_in() {
    let source=SPEC.replace("/reports/{reference}","/institutions/{org}/reports/{reference}/status")
        .replace("- name: reference","- {name: org, in: path, required: true, schema: {type: string}}\n      - name: reference");
    let result = import_openapi(&source).unwrap();
    let mut doc: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(
        doc["routes"][0]["path"],
        "/institutions/{org}/reports/{reference}/status"
    );
    let missing = source.replace("name: org", "name: other");
    assert!(import_openapi(&missing).is_err());
    doc["contract"]["paths"]["/reports"]["post"]["responses"]["201"]["content"]["application/json"]
        ["schema"] = json!({"type":"unsupported"});
    load(&doc.to_string()).unwrap();
    doc["validate_responses"] = json!(true);
    assert!(
        load(&doc.to_string())
            .err()
            .unwrap()
            .contains("unsupported schema")
    );
}
