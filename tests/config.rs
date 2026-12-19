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
