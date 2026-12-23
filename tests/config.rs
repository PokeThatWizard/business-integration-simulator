use business_integration_simulator::{MAX_BYTES, load};

const BASE: &str = r#"schema_version: 1
name: test
routes:
  - method: GET
    path: /path
    rules:
      - name: valid
        actions: [{ respond: { status: 200 } }]
"#;

#[test]
fn rejects_broken_contracts() {
    // A sequence used to deserialize as a positional response struct.
    assert!(load(&BASE.replace("{ status: 200 }", "[200]")).is_err());
    for (from, to) in [
        ("schema_version: 1", "schema_version: 2"),
        ("schema_version: 1", "schema_version: 3"),
        ("schema_version: 1", "schema_version: '1'"),
        ("name: test", "name: 42"),
        ("name: test", "name: bad.name"),
        ("name: test", "name: ''"),
        ("name: test", "name: test\nunknown: true"),
        ("GET", "get"),
        ("/path", "/path/"),
        ("/path", "/{id}"),
        ("/path", "/a/../b"),
        ("status: 200", "status: 199"),
        ("status: 200", "status: 600"),
        ("status: 200", "status: '200'"),
        ("status: 200", "status: 204, json: null"),
        ("status: 200", "status: 205, json: 1"),
        ("status: 200", "status: 304, json: {}"),
        ("status: 200", "status: 200, body: text"),
        ("respond:", "store:"),
        ("[{ respond: { status: 200 } }]", "[]"),
        ("actions:", "when: {}\n        actions:"),
        ("actions:", "priority: 2147483648\n        actions:"),
        (
            "actions:",
            "when: { headers: { x-a: a, X-A: a } }\n        actions:",
        ),
        (
            "actions:",
            "when: { headers: { 'bad name': a } }\n        actions:",
        ),
        ("actions:", "when: { query: { a: 42 } }\n        actions:"),
        ("actions:", "when: { query: {} }\n        actions:"),
        ("actions:", "when: null\n        actions:"),
        ("actions:", "respond:"),
        (
            "[{ respond: { status: 200 } }]",
            "[{ respond: { status: 200 } }, { respond: { status: 201 } }]",
        ),
    ] {
        let input = BASE.replace(from, to);
        assert!(load(&input).is_err(), "accepted {input}");
    }
    assert!(load(include_str!("fixtures/duplicate.yaml")).is_err());
    let err = load(&BASE.replace("200", "700")).err().unwrap();
    assert!(
        err.contains("routes[0].rules[0].actions[0].respond.status"),
        "{err}"
    );
    for key in ["  - method:", "      - name:"] {
        let dup = format!("{BASE}{}", &BASE[BASE.find(key).unwrap()..]);
        assert!(load(&dup).err().unwrap().contains("duplicate"));
    }
}

#[test]
fn file_and_collection_limits() {
    let mut input = format!("{BASE}#{}", "x".repeat(MAX_BYTES - BASE.len() - 1));
    load(&input).unwrap();
    input.push('x');
    assert!(load(&input).is_err());
    for (marker, unique) in [("  - method:", "/path"), ("      - name:", "valid")] {
        let (prefix, item) = BASE.split_at(BASE.find(marker).unwrap());
        let build = |n: usize| {
            let mut input = prefix.to_owned();
            for i in 0..n {
                input.push_str(&item.replace(unique, &format!("{unique}{i}")));
            }
            input
        };
        load(&build(128)).unwrap();
        assert!(load(&build(129)).is_err());
    }
}

#[test]
fn reports_shadowing_and_unreachable_fallback() {
    let doc = BASE.replace("    rules:", "    fallback: { status: 500 }\n    rules:");
    let rule = &BASE[BASE.find("      - name:").unwrap()..];
    let scenario = load(&format!("{doc}{}", rule.replace("valid", "other"))).unwrap();
    assert_eq!(
        scenario.warnings(),
        [
            "GET /path: valid shadows other",
            "GET /path: fallback is unreachable"
        ]
    );
    assert!(
        load(include_str!("../examples/reporting.yaml"))
            .unwrap()
            .warnings()
            .is_empty()
    );
}

#[test]
fn managed_config_rejects_bad_bindings_before_serving() {
    const EXAMPLE: &str = include_str!("../examples/reporting-stateful.yaml");
    load(EXAMPLE).unwrap();
    for (from, to, cause) in [
        ("schema_version: 2", "schema_version: 1", "initial_data"),
        (
            "collection: reports",
            "collection: absent",
            "unknown collection",
        ),
        (
            "${vars.report_id}",
            "${vars.later}",
            "unavailable reference",
        ),
        (
            "${request.body}",
            "${request.path.id}",
            "unavailable reference",
        ),
        (
            "${request.body}",
            "prefix-${vars.report_id}",
            "unavailable reference",
        ),
        ("path: /reports/{id}", "path: /reports/{other}", "invalid"),
        ("path: /reports/{id}", "path: /{id}/{id}", "invalid"),
        (
            "generate_id: { as: report_id }",
            "generate_id: { as: report_id }\n          - generate_id: { as: report_id }",
            "duplicate variable",
        ),
        (
            "- generate_id: { as: report_id }",
            "- respond: { status: 201 }",
            "exactly once",
        ),
        (
            "- generate_id: { as: report_id }",
            "- generate_id: [report_id]",
            "must be a mapping",
        ),
        (
            "- generate_id: { as: report_id }",
            "- generate_id: { as: report_id, extra: true }",
            "unknown field",
        ),
        (
            "- generate_id: { as: report_id }",
            "- schedule: { after: 5s }",
            "unknown variant",
        ),
        (
            "- respond: { status: 200, json: \"${vars.report}\" }",
            "- generate_id: { as: next }",
            "end with respond",
        ),
    ] {
        let config = EXAMPLE.replace(from, to);
        assert_ne!(config, EXAMPLE);
        let error = load(&config)
            .err()
            .unwrap_or_else(|| panic!("accepted {to}"));
        assert!(error.contains(cause), "{to}: {error}");
    }
    let overlap = format!(
        "{EXAMPLE}\n  - method: GET\n    path: /reports/sample\n    rules: [{{name: literal, actions: [{{respond: {{status: 200}}}}]}}]"
    );
    // v0.8 resolves the literal before the parameter regardless of declaration order.
    load(&overlap).unwrap();
    let actions = EXAMPLE.replace(
        "- generate_id: { as: report_id }",
        &"- generate_id: { as: id }\n          ".repeat(16),
    );
    assert!(load(&actions).err().unwrap().contains("16"));
}

#[test]
fn managed_record_limit_is_validated_at_startup() {
    let mut doc = serde_json::json!({"schema_version":2,"name":"seed","initial_data":{"items":{}},
        "routes":[{"path":"/","method":"GET","rules":[{"name":"ok","actions":[{"respond":{"status":200}}]}]}]});
    for n in 0..1024 {
        doc["initial_data"]["items"][format!("k{n}")] = serde_json::json!(n);
    }
    load(&doc.to_string()).unwrap();
    doc["initial_data"]["items"]["other"] = serde_json::json!(false);
    assert!(
        load(&doc.to_string())
            .err()
            .unwrap()
            .contains("instance_capacity")
    );
}

#[test]
fn rejects_invalid_workflows_and_untrusted_destinations() {
    const SCENARIO: &str = include_str!("../examples/reporting-workflow.yaml");
    assert!(load(SCENARIO).unwrap().warnings().is_empty());
    for (from, to) in [
        ("schema_version: 3", "schema_version: 2"),
        ("clock: virtual", "clock: other"),
        ("event: accept", "event: missing"),
        ("after_ms: 5000", "after_ms: 0"),
        ("after_ms: 5000", "after_ms: -2"),
        ("request_number: 1", "request_number: 0"),
        ("collection: reports", "collection: missing"),
        ("set: { technical: ACCEPTED }", "set: {}"),
        ("manual: true", "manual: null"),
        ("event: reject", "unknown: reject"),
        (
            "list: { collection: reports, as: all }",
            "list: [reports, all]",
        ),
        ("field: validation", "field: ''"),
        ("field: validation", "field: validation, extra: true"),
    ] {
        let doc = SCENARIO.replace(from, to);
        assert_ne!(doc, SCENARIO);
        assert!(load(&doc).is_err(), "accepted {to}");
    }
    let add = |url: &str| {
        SCENARIO.replace(
            "manual: true",
            &format!("manual: true\n      webhook: '{url}'"),
        )
    };
    load(&add("http://127.0.0.1:8123/notify")).unwrap();
    for invalid in [
        "http://localhost:8123/",
        "https://127.0.0.1:8123/",
        "http://127.0.0.1:0/",
        "http://127.0.0.1:80@other:80/",
        "http://127.0.0.1:8123/notify?secret=a",
        "http://127.0.0.1:8123//other",
        "http://192.0.2.1:80/",
        "http://127.0.0.1:9000/#frag",
    ] {
        assert!(load(&add(invalid)).is_err(), "accepted {invalid}");
    }
}

#[test]
fn rejects_ambiguous_routes_unbound_names_and_invalid_faults() {
    let doc = include_str!("../examples/resilience.yaml");
    load(doc).unwrap();
    for change in [
        doc.replace("delay_ms: 100", "delay_ms: 30001"),
        doc.replace("fault: disconnect", "fault: null"),
        doc.replace("fault: disconnect", "fault: other"),
        doc.replace("status: 201, fault", "status: 204, fault"),
        doc.replace("fault: disconnect", "fault: disconnect, json: {}"),
        doc.replace("request.path.reference", "request.path.missing"),
        doc.replace("path: { institution:", "path: { unknown:"),
        doc.replace(
            "path: /institutions/{institution}/reports/{reference}",
            "path: /{a}/{b}/{c}/{d}/{e}/{f}/{g}/{h}/{i}",
        ),
        doc.replace(
            "path: /institutions/{institution}/reports/{reference}",
            "path: /institutions/{institution}/reports/{institution}",
        ),
    ] {
        assert_ne!(change, doc);
        assert!(load(&change).is_err());
    }
    let overlap=doc.replace("contract:", "  - method: GET\n    path: /institutions/ACME/{kind}/{item}\n    rules: [{ name: other, actions: [{ respond: { status: 201 } }] }]\ncontract:");
    assert!(load(&overlap).err().unwrap().contains("ambiguous"));
}
