//! Public compatibility and offline operations use the packaged CLI contract.
use super::{Server, TIMEOUT, send, shared::setup, workspace::Temp};
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpListener,
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const CONFIG: &str = "examples/reporting-workflow.yaml";
const CREATE: &str = "POST /admin/v1/instances";
const SUBMIT: &str = "POST /instances/1/reports";
const CONTROL: &str = "POST /admin/v1/instances/1/controls";
const METRICS: &str = "GET /admin/v1/metrics";

fn cli(args: &[&str], code: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_bis"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Listening on"));
    output
}

#[test]
fn cli_validation_never_binds_creates_database_or_executes_callbacks() {
    let temp = Temp::new("offline");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    for config in [
        "examples/reporting.yaml",
        "examples/reporting-stateful.yaml",
        CONFIG,
        "examples/webhook.yaml",
    ] {
        cli(&["--config", config, "--validate", "--port", &port], 0);
    }
    cli(
        &[
            "--validate",
            "--config",
            CONFIG,
            "--database",
            temp.path(),
            "--metrics",
            "--openapi",
            "examples/reporting.openapi.yaml",
            "--strict",
        ],
        0,
    );
    assert!(!Path::new(temp.path()).exists());
    cli(&["--validate", "--config", CONFIG, "--strict"], 1);
    cli(
        &[
            "--config",
            "examples/reporting.yaml",
            "--validate",
            "--database",
            temp.path(),
        ],
        1,
    );
    cli(
        &["--config", "tests/fixtures/duplicate.yaml", "--validate"],
        1,
    );
    cli(
        &["--config", CONFIG, "--validate", "--backup-to", temp.path()],
        2,
    );
    cli(&["--validate"], 2);
    let version = cli(&["--version"], 0);
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        format!("bis {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn upgrade_v09_checkpoint_preserves_due_event_and_allocator() {
    let temp = Temp::new("upgrade");
    let db = rusqlite::Connection::open(temp.path()).unwrap();
    db.execute_batch(include_str!("../fixtures/v0.9-workspace.sql"))
        .unwrap();
    drop(db);
    let source = fs::read(temp.path()).unwrap();
    let config = format!("{}.yaml", temp.path());
    fs::write(
        &config,
        include_str!("../../examples/reporting-workflow.yaml").replace("\r\n", "\n"),
    )
    .unwrap();
    let upgraded = format!("{}.restored", temp.path());
    cli(
        &[
            "--config",
            &config,
            "--database",
            temp.path(),
            "--restore-to",
            &upgraded,
        ],
        0,
    );
    assert_eq!(fs::read(temp.path()).unwrap(), source);
    let start = || Server::with_options(&config, &["--database", &upgraded]);
    let server = start();
    let summary = send(server.1, "GET /admin/v1/instances/1", "", "").json();
    assert_eq!(summary["workflow"]["now_ms"], 5000);
    assert_eq!(summary["interactions"], 2);
    assert_eq!(
        send(server.1, CONTROL, "", r#"{"advance_ms":10000}"#).status,
        200
    );
    drop(server);
    let server = start();
    let record = send(server.1, "GET /instances/1/reports/1", "", "").json();
    assert_eq!(record["report"]["validation"], "ACCEPTED");
    assert_eq!(send(server.1, SUBMIT, "", "{}").json()["reference"], "2");
    assert_eq!(send(server.1, CREATE, "", "").json()["id"], 2);
}

#[test]
fn shared_copy_is_exclusive_verified_and_never_overwrites() {
    let temp = Temp::new("backup");
    let (policy, keys) = setup();
    let file = format!("{}.json", temp.path());
    fs::write(&file, policy.to_string()).unwrap();
    let backup = format!("{}.bak", temp.path());
    let restored = format!("{}.restored", temp.path());
    let start = |path: &str| {
        Server::with_options(
            CONFIG,
            &["--database", path, "--shared", &file, "--catalog"],
        )
    };
    let server = start(temp.path());
    let a = server.1;
    let key = &keys[2];
    let path = "PUT /admin/v1/scenarios/reporting-workflow/0";
    assert_eq!(
        send(
            a,
            path,
            &keys[1],
            include_str!("../../examples/reporting-workflow.yaml")
        )
        .status,
        201
    );
    assert_eq!(
        send(
            a,
            CREATE,
            key,
            r#"{"scenario":"reporting-workflow","revision":1}"#
        )
        .status,
        201
    );
    assert_eq!(send(a, SUBMIT, key, "{}").status, 201);
    assert_eq!(
        send(
            a,
            "PUT /admin/v1/instances/1/access",
            key,
            r#"{"readers":["viewer"]}"#
        )
        .status,
        200
    );
    let copy = |src: &str, flag: &str, dest: &str, code| {
        cli(
            &[
                "--config",
                CONFIG,
                "--database",
                src,
                flag,
                dest,
                "--shared",
                &file,
            ],
            code,
        )
    };
    copy(temp.path(), "--backup-to", &backup, 1);
    assert!(!Path::new(&backup).exists());
    drop(server);
    let original = fs::read(temp.path()).unwrap();
    copy(temp.path(), "--backup-to", &backup, 0);
    let saved = fs::read(&backup).unwrap();
    copy(temp.path(), "--backup-to", &backup, 1);
    copy(&backup, "--restore-to", temp.path(), 1);
    cli(
        &[
            "--config",
            CONFIG,
            "--database",
            &backup,
            "--restore-to",
            &restored,
        ],
        1,
    );
    assert!(!Path::new(&restored).exists());
    copy(&backup, "--restore-to", &restored, 0);
    assert_eq!(fs::read(temp.path()).unwrap(), original);
    assert_eq!(fs::read(&backup).unwrap(), saved);
    let server = start(&restored);
    let info = send(server.1, "GET /admin/v1/instances/1", &keys[3], "").json();
    assert_eq!(info["revision"], 1);
    assert_eq!(info["access"]["owner"], "tester");
    assert_eq!(info["workflow"]["pending"], 2);
    assert_eq!(info["interactions"], 1);
    assert_eq!(send(server.1, SUBMIT, &keys[3], "{}").status, 403);
    let broken = format!("{}.bad", temp.path());
    let dest = format!("{}.invalid", temp.path());
    fs::write(&broken, "truncated").unwrap();
    copy(&broken, "--restore-to", &dest, 1);
    assert!(!Path::new(&dest).exists());
}

#[test]
fn metrics_are_opt_in_aggregate_and_admin_only() {
    let temp = Temp::new("metrics");
    let (policy, keys) = setup();
    fs::write(temp.path(), policy.to_string()).unwrap();
    let off = Server::start(CONFIG);
    assert_eq!(send(off.1, METRICS, "", "").status, 404);
    let server = Server::with_options(CONFIG, &["--metrics", "--shared", temp.path()]);
    let a = server.1;
    assert_eq!(send(a, METRICS, "", "").status, 401);
    assert_eq!(send(a, METRICS, &keys[2], "").status, 403);
    assert_eq!(send(a, CREATE, &keys[2], "").status, 201);
    assert_eq!(send(a, SUBMIT, &keys[2], "{}").status, 201);
    let result = send(a, METRICS, &keys[0], "");
    assert_eq!(result.status, 200);
    assert!(result.headers.contains("text/plain; version=0.0.4"));
    for line in [
        "bis_http_requests_total 4",
        "bis_http_errors_total 2",
        "bis_active_instances 1",
        "bis_pending_events 2",
        "bis_webhook_retries_total 0",
    ] {
        assert!(result.body.lines().any(|s| s == line), "{}", result.body);
    }
    assert!(!result.body.contains("tester") && !result.body.contains('{'));
    assert_eq!(
        send(a, "POST /admin/v1/instances/1/reset", &keys[2], "").status,
        200
    );
    assert!(
        send(a, METRICS, &keys[0], "")
            .body
            .contains("bis_pending_events 0\n")
    );
}

#[test]
fn json_logs_link_committed_requests_jobs_and_callbacks_without_payloads() {
    let temp = Temp::new("json");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let source = include_str!("../../examples/reporting-workflow.yaml").replace(
        "set: { technical: ACCEPTED }",
        &format!("set: {{ technical: ACCEPTED }}\n      webhook: http://{endpoint}/private-url"),
    );
    fs::write(temp.path(), source).unwrap();
    let logs = format!("{}.log", temp.path());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_bis"));
    cmd.args(["--config", temp.path(), "--port", "0", "--json-logs"])
        .stderr(Stdio::from(fs::File::create(&logs).unwrap()));
    let server = Server::spawn_with_stderr(cmd);
    let reject = thread::spawn(move || {
        use std::io::{BufRead, BufReader, Read, Write};
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        let mut reader = BufReader::new(&socket);
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert!(reader.read_line(&mut headers).unwrap() > 0);
        }
        let length = headers
            .to_ascii_lowercase()
            .lines()
            .find_map(|s| {
                s.strip_prefix("content-length: ")
                    .map(|n| n.parse::<usize>().unwrap())
            })
            .unwrap();
        reader.read_exact(&mut vec![0; length]).unwrap();
        socket
            .write_all(b"HTTP/1.1 503 Test\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
    });
    assert_eq!(send(server.1, CREATE, "", "").status, 201);
    assert_eq!(
        send(
            server.1,
            SUBMIT,
            "Authorization: Bearer private-token\r\n",
            r#"{"private-data":true}"#
        )
        .status,
        201
    );
    assert_eq!(
        send(server.1, CONTROL, "", r#"{"advance_ms":5000}"#).status,
        200
    );
    let start = Instant::now();
    loop {
        let text = fs::read_to_string(&logs).unwrap();
        assert!(!text.contains("private-"));
        if text.contains("webhook_rejected") && text.ends_with('\n') {
            let rows: Vec<Value> = text
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            for kind in ["simulation", "event", "webhook"] {
                let row = rows.iter().find(|r| r["kind"] == kind).unwrap();
                assert_eq!(row["origin_sequence"], json!(1));
                assert_eq!(row["generation"], 0);
                assert_eq!(row["instance_id"], 1);
            }
            break;
        }
        assert!(start.elapsed() < TIMEOUT, "{text}");
        thread::sleep(Duration::from_millis(20));
    }
    reject.join().unwrap();
}
