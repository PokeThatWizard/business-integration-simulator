use super::{Response, Server, TIMEOUT, send, workspace::Temp};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener},
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
const CONFIG: &str = "examples/authentication.yaml";
const CREATE: &str = "POST /admin/v1/instances";
const LIST: &str = "GET /admin/v1/instances";
const SHARE: &str = "PUT /admin/v1/instances/1/access";
const CONTROL: &str = "POST /admin/v1/instances/1/controls";
const RESET: &str = "POST /admin/v1/instances/1/reset";
const DELETE: &str = "DELETE /admin/v1/instances/1";
const HISTORY: &str = "GET /admin/v1/instances/1/interactions";
const SUBMIT: &str = "POST /instances/1/reports";
const SNAPSHOT: &str = "GET /admin/v1/instances/1/snapshot";

pub(super) fn setup() -> (Value, Vec<String>) {
    let mut users = Vec::new();
    let mut headers = Vec::new();
    for role in ["admin", "developer", "tester", "viewer"] {
        let (key, digest) = business_integration_simulator::generate_key().unwrap();
        users.push(json!({"name":role,"role":role,"key_sha256":digest}));
        headers.push(format!("X-BIS-Key: {key}\r\n"));
    }
    (
        json!({"users":users,"instances_per_user":1,"requests_per_minute":600,"instance_ttl_seconds":3600}),
        headers,
    )
}

fn check(addr: SocketAddr, path: &str, header: &str, body: &str, status: u16) -> Response {
    let response = send(addr, path, header, body);
    assert_eq!(response.status, status, "{path} {}", response.body);
    response
}

#[test]
fn shared_ownership_reader_grants_and_catalog_survive_restart() {
    let temp = Temp::new("shared");
    let file = format!("{}.json", temp.path());
    let (policy, h) = setup();
    fs::write(&file, policy.to_string()).unwrap();
    let start = || {
        Server::with_options(
            CONFIG,
            &[
                "--dashboard",
                "--database",
                temp.path(),
                "--shared",
                &file,
                "--catalog-webhooks",
            ],
        )
    };
    let server = start();
    let a = server.1;
    for path in ["GET /healthz", "GET /readyz"] {
        check(a, path, "", "", 204);
    }
    check(a, "GET /dashboard", "", "", 200);
    for header in [
        String::new(),
        h[2].repeat(2),
        "Authorization: Bearer demo-access\r\n".into(),
    ] {
        check(a, CREATE, &header, "", 401);
    }
    check(a, CREATE, &h[3], "", 403);
    check(a, "GET /admin/v1/audit", &h[1], "", 403);
    check(
        a,
        "GET /admin/v1/designer/templates/authentication",
        &h[2],
        "",
        403,
    );
    check(
        a,
        "GET /admin/v1/designer/templates/authentication",
        &h[1],
        "",
        200,
    );
    let save = "PUT /admin/v1/scenarios/authentication/0";
    check(a, save, &h[2], "", 403);
    check(
        a,
        save,
        &h[1],
        include_str!("../../examples/authentication.yaml"),
        201,
    );
    check(
        a,
        "PUT /admin/v1/scenarios/callback/0",
        &h[1],
        include_str!("../../examples/webhook.yaml"),
        422,
    );
    let launch = r#"{"scenario":"authentication","revision":1}"#;
    let summary = check(a, CREATE, &h[2], launch, 201).json();
    assert_eq!(summary["access"]["owner"], "tester");
    check(a, CREATE, &h[2], "", 409);
    assert_eq!(check(a, LIST, &h[1], "", 200).json(), json!([]));
    for path in [
        SNAPSHOT,
        HISTORY,
        RESET,
        DELETE,
        CONTROL,
        SUBMIT,
        "GET /instances/1/reports",
        SHARE,
    ] {
        check(a, path, &h[1], "", 404);
    }
    check(a, SHARE, &h[2], r#"{"readers":["ghost"]}"#, 400);
    check(
        a,
        SHARE,
        &h[2],
        r#"{"readers":["viewer","developer"]}"#,
        200,
    );
    check(a, RESET, &h[0], "", 200);
    drop(server);
    temp.rejected(CONFIG);
    let server = start();
    let a = server.1;
    for header in [&h[1], &h[3]] {
        let view = check(a, SNAPSHOT, header, "", 200).json();
        assert_eq!(
            view["summary"]["access"]["expires_ms"],
            summary["access"]["expires_ms"]
        );
        check(
            a,
            "GET /admin/v1/instances/1/interactions.csv",
            header,
            "",
            200,
        );
        for path in [
            SUBMIT,
            RESET,
            DELETE,
            CONTROL,
            SHARE,
            "GET /instances/1/reports",
            "DELETE /admin/v1/instances/1/interactions",
        ] {
            check(a, path, header, "", 403);
        }
    }
    check(a, SHARE, &h[2], r#"{"readers":[]}"#, 200);
    check(a, HISTORY, &h[3], "", 404);
    check(a, DELETE, &h[0], "", 204);
    let audit = check(a, "GET /admin/v1/audit", &h[0], "", 200);
    assert!(audit.body.contains("share") && audit.body.contains("403"));
    for k in h {
        assert!(!audit.body.contains(k[11..].trim()))
    }
}

#[test]
fn simulated_credentials_are_independent_and_expire_on_virtual_time() {
    let temp = Temp::new("mock");
    let (policy, h) = setup();
    fs::write(temp.path(), policy.to_string()).unwrap();
    let server = Server::with_options(CONFIG, &["--shared", temp.path()]);
    let a = server.1;
    let h = &h[2];
    check(a, CREATE, h, "", 201);
    let post =
        |path: &str, auth: &str, status| check(a, path, &format!("{h}{auth}\r\n"), "", status);
    let issue = "POST /instances/1/oauth/token";
    let refresh = "POST /instances/1/oauth/refresh";
    let bearer = "Authorization: Bearer demo-access";
    check(a, issue, "Authorization: Basic ZGVtbzpkZW1v\r\n", "", 401);
    post(issue, "Authorization: Basic bad", 401);
    post(SUBMIT, bearer, 401);
    post(SUBMIT, "Authorization: Bearer demo-reader", 403);
    post(SUBMIT, "X-API-Key: demo-key", 202);
    post(issue, "Authorization: Basic ZGVtbzpkZW1v", 200);
    check(a, CONTROL, h, r#"{"advance_ms":4999}"#, 200);
    post(SUBMIT, bearer, 202);
    check(a, CONTROL, h, r#"{"advance_ms":1}"#, 200);
    post(SUBMIT, bearer, 401);
    check(a, refresh, h, "{}", 400);
    check(a, refresh, h, r#"{"refresh_token":"demo-refresh"}"#, 200);
    post(SUBMIT, bearer, 401);
    post(SUBMIT, "Authorization: Bearer demo-renewed", 202);
    let log = check(a, HISTORY, h, "", 200);
    assert!(!log.body.contains("demo-"));
}

#[test]
fn quota_is_atomic_expiration_releases_it_and_rates_are_per_user() {
    let temp = Temp::new("limits");
    let (mut policy, h) = setup();
    policy["instance_ttl_seconds"] = json!(1);
    fs::write(temp.path(), policy.to_string()).unwrap();
    let server = Server::with_options(CONFIG, &["--shared", temp.path()]);
    let a = server.1;
    let mut statuses = thread::scope(|s| {
        let jobs: Vec<_> = (0..4)
            .map(|_| s.spawn(|| send(a, CREATE, &h[2], "").status))
            .collect();
        jobs.into_iter()
            .map(|j| j.join().unwrap())
            .collect::<Vec<_>>()
    });
    statuses.sort();
    assert_eq!(statuses, [201, 409, 409, 409]);
    let deadline = Instant::now() + TIMEOUT;
    while send(a, LIST, &h[2], "").json() != json!([]) {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(50));
    }
    check(a, RESET, &h[2], "", 404);
    assert_eq!(check(a, CREATE, &h[2], "", 201).json()["id"], 2);
    drop(server);
    policy["requests_per_minute"] = json!(1);
    fs::write(temp.path(), policy.to_string()).unwrap();
    let server = Server::with_options(CONFIG, &["--shared", temp.path()]);
    check(server.1, LIST, &h[2], "", 200);
    check(server.1, CREATE, &h[2], "", 429);
    check(server.1, LIST, &h[0], "", 200);
}

#[test]
fn bootstrap_creates_once_and_never_stores_the_raw_key() {
    let temp = Temp::new("init");
    let init = || {
        Command::new(env!("CARGO_BIN_EXE_bis"))
            .args(["--init-shared", temp.path()])
            .output()
            .unwrap()
    };
    let output = init();
    assert!(output.status.success());
    let key = String::from_utf8(output.stdout).unwrap();
    let key = key.trim();
    assert_eq!(key.len(), 64);
    assert!(!init().status.success());
    assert!(!fs::read_to_string(temp.path()).unwrap().contains(key));
    let server = Server::with_options(CONFIG, &["--shared", temp.path()]);
    let session = check(
        server.1,
        "GET /admin/v1/session",
        &format!("X-BIS-Key: {key}\r\n"),
        "",
        200,
    );
    assert!(!session.body.contains("key_sha256"));
}

fn tls_receiver(file: &str) -> (u16, mpsc::Receiver<Value>, thread::JoinHandle<()>) {
    use tokio_rustls::rustls::{
        ServerConfig, ServerConnection, StreamOwned, pki_types::PrivatePkcs8KeyDer,
    };
    let identity = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let cert = identity.cert.der().clone();
    fs::write(file, &cert).unwrap();
    let key = PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der());
    #[expect(
        deprecated,
        reason = "match the ring provider used for the webhook client"
    )]
    let provider = tokio_rustls::rustls::crypto::ring::default_provider();
    let config = std::sync::Arc::new(
        ServerConfig::builder_with_provider(provider.into())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key.into())
            .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    let task = thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        for status in [503, 503, 204, 302, 503, 503] {
            let start = Instant::now();
            let socket = loop {
                if let Ok((socket, _)) = listener.accept() {
                    break socket;
                }
                assert!(start.elapsed() < TIMEOUT);
                thread::sleep(Duration::from_millis(5));
            };
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(TIMEOUT)).unwrap();
            let tls = ServerConnection::new(config.clone()).unwrap();
            let mut reader = BufReader::new(StreamOwned::new(tls, socket));
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut headers).unwrap() > 0)
            }
            assert!(headers.starts_with("POST /notify HTTP/1.1"));
            assert!(headers.contains("Bearer receiver-demo"));
            let len = headers
                .to_ascii_lowercase()
                .lines()
                .find_map(|s| {
                    s.strip_prefix("content-length: ")
                        .map(|n| n.parse::<usize>().unwrap())
                })
                .unwrap();
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            write!(reader.get_mut(),"HTTP/1.1 {status} Test\r\nContent-Length: 0\r\nConnection: close\r\nLocation: /wrong\r\n\r\n").unwrap();
            reader.get_mut().flush().unwrap();
            tx.send(serde_json::from_slice(&body).unwrap()).unwrap();
        }
        thread::sleep(Duration::from_millis(850));
        assert!(
            listener.accept().is_err(),
            "unexpected retry after deletion"
        );
    });
    (port, rx, task)
}

#[test]
fn pinned_https_retries_exhaust_redeliver_and_stop_on_reset_or_delete() {
    let temp = Temp::new("webhooks");
    let file = temp.path();
    let ca = format!("{file}.der");
    let (port, rx, task) = tls_receiver(&ca);
    let (mut policy, h) = setup();
    policy["destinations"] = json!([{"name":"audit","url":format!("https://localhost:{port}/notify"),
        "address":"127.0.0.1","ca_der":ca,"attempts":2,"backoff_ms":600,"timeout_ms":3000,
        "bearer_env":"BIS_TEST_RECEIVER","payload":{"id":"$key","epoch":"$generation","topic":"completed"}}]);
    fs::write(file, policy.to_string()).unwrap();
    let config = format!("{file}.yaml");
    fs::write(
        &config,
        include_str!("../../examples/webhook.yaml")
            .replace("http://127.0.0.1:8123/notify", "destination:audit"),
    )
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_bis"));
    command
        .env("BIS_TEST_RECEIVER", "receiver-demo")
        .args(["--config", &config, "--shared", file, "--port", "0"]);
    let server = Server::spawn_command(command);
    let a = server.1;
    let h = &h[2];
    let trigger = || {
        check(a, CONTROL, h, r#"{"trigger":"notify","key":"sample"}"#, 200);
    };
    let wait = |expected: &str| {
        let start = Instant::now();
        loop {
            let history = check(a, HISTORY, h, "", 200).json();
            let last = history.as_array().unwrap().last().unwrap();
            if last["outcome"] == expected {
                return;
            }
            assert!(
                start.elapsed() < TIMEOUT,
                "waiting for {expected}, got {history}"
            );
            thread::sleep(Duration::from_millis(15));
        }
    };
    let next = |generation: u64| {
        assert_eq!(
            rx.recv_timeout(TIMEOUT).unwrap(),
            json!({"id":"sample","epoch":generation,"topic":"completed"})
        )
    };
    check(a, CREATE, h, "", 201);
    trigger();
    next(0);
    next(0);
    wait("webhook_exhausted");
    check(a, "POST /admin/v1/instances/1/redeliver", h, "", 202);
    next(0);
    wait("delivered");
    trigger();
    next(0);
    wait("webhook_rejected");
    trigger();
    next(0);
    wait("webhook_retry");
    check(a, RESET, h, "", 200);
    assert!(matches!(
        rx.recv_timeout(Duration::from_millis(800)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    check(a, "POST /admin/v1/instances/1/redeliver", h, "", 409);
    trigger();
    next(1);
    wait("webhook_retry");
    check(a, DELETE, h, "", 204);
    task.join().unwrap();
}

#[test]
fn invalid_policy_and_unapproved_destinations_fail_closed() {
    use business_integration_simulator::{Workspace, WorkspaceOptions};
    let (mut policy, _) = setup();
    let launch = |policy: &Value, scenario: &str| {
        Workspace::open(
            scenario,
            None,
            false,
            WorkspaceOptions {
                shared: Some(policy.to_string()),
                database: None,
                database_limit_mib: 32,
                history_limit: 256,
                history_ttl_seconds: None,
                dashboard: true,
                catalog: false,
                catalog_webhooks: true,
            },
        )
    };
    let local = include_str!("../../examples/webhook.yaml");
    let named = local.replace("http://127.0.0.1:8123/notify", "destination:reports");
    assert!(launch(&policy, local).is_err());
    assert!(launch(&policy, &named).is_err());
    policy["destinations"] = json!([{"name":"reports","url":"https://example.test:443/callback","address":"192.0.2.1","attempts":1,"backoff_ms":10,"timeout_ms":100}]);
    assert!(launch(&policy, &named).is_ok());
    for bad in [
        "http://example.test:443/",
        "https://user@example.test:443/",
        "https://example.test:443/?redirect=x",
        "https://example.test:443/#x",
        "https://example.test:443//evil",
    ] {
        let mut p = policy.clone();
        p["destinations"][0]["url"] = json!(bad);
        assert!(launch(&p, &named).is_err(), "{bad}");
    }
    for field in ["name", "key_sha256"] {
        let mut p = policy.clone();
        p["users"][1][field] = p["users"][0][field].clone();
        assert!(launch(&p, &named).is_err());
    }
    policy["destinations"][0]["attempts"] = json!(6);
    assert!(launch(&policy, &named).is_err());
}

#[test]
fn suspended_readers_lose_access_on_revocation_and_slots_are_isolated() {
    let temp = Temp::new("slow-reader");
    let (policy, h) = setup();
    fs::write(temp.path(), policy.to_string()).unwrap();
    let server = Server::with_options(CONFIG, &["--shared", temp.path(), "--dashboard"]);
    let a = server.1;
    check(a, CREATE, &h[2], "", 201);
    check(a, SHARE, &h[2], r#"{"readers":["viewer"]}"#, 200);
    let mut pending = Vec::new();
    for _ in 0..8 {
        let mut socket = std::net::TcpStream::connect_timeout(&a, TIMEOUT).unwrap();
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        write!(socket,"{SNAPSHOT} HTTP/1.1\r\nHost: localhost\r\n{}Transfer-Encoding: chunked\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n",h[3]).unwrap();
        let mut interim = [0u8; 25];
        socket.read_exact(&mut interim).unwrap();
        assert_eq!(&interim, b"HTTP/1.1 100 Continue\r\n\r\n");
        pending.push(socket);
    }
    check(a, SNAPSHOT, &h[3], "", 429);
    check(a, SHARE, &h[2], r#"{"readers":[]}"#, 200);
    for mut socket in pending {
        socket.write_all(b"0\r\n\r\n").unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 404 "), "{response}");
    }
}

#[test]
fn simulator_key_is_removed_before_header_matching() {
    let temp = Temp::new("header");
    let (policy, h) = setup();
    fs::write(temp.path(), policy.to_string()).unwrap();
    let config = format!("{}.yaml", temp.path());
    let probe = include_str!("../../examples/authentication.yaml").replace(
        "X-API-Key: demo-key",
        &format!("X-BIS-Key: \"{}\"", h[2].split_once(": ").unwrap().1.trim()),
    );
    fs::write(&config, probe).unwrap();
    let server = Server::with_options(&config, &["--shared", temp.path()]);
    check(server.1, CREATE, &h[2], "", 201);
    check(server.1, SUBMIT, &h[2], "", 401);
}
