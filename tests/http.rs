use business_integration_simulator::MAX_BYTES;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const EXAMPLE: &str = "examples/reporting.yaml";
const TIMEOUT: Duration = Duration::from_secs(10);

#[path = "support/managed.rs"]
mod managed;

#[path = "support/messaging.rs"]
mod messaging;
#[path = "support/rules.rs"]
mod rules;
#[path = "support/scripts.rs"]
mod scripts;
#[path = "support/transforms.rs"]
mod transforms;
#[path = "support/workflow.rs"]
mod workflow;

#[path = "support/contract.rs"]
mod contract;

#[path = "support/docker.rs"]
mod docker;

#[path = "support/dashboard.rs"]
mod dashboard;

#[path = "support/designer.rs"]
mod designer;

#[path = "support/workspace.rs"]
mod workspace;

#[path = "support/resilience.rs"]
mod resilience;
#[path = "support/shared.rs"]
mod shared;
#[path = "support/stable.rs"]
mod stable;

struct Server(Child, SocketAddr);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Server {
    fn start(config: &str) -> Self {
        Self::with_options(config, &[])
    }

    fn with_options(config: &str, options: &[&str]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_bis"));
        command
            .args(["--config", config, "--port", "0"])
            .args(options);
        Self::spawn_command(command)
    }

    fn spawn_command(mut command: Command) -> Self {
        command.stderr(Stdio::null());
        Self::spawn_with_stderr(command)
    }

    fn spawn_with_stderr(mut command: Command) -> Self {
        let child = command.stdout(Stdio::piped()).spawn().unwrap();
        let mut server = Server(child, ([127, 0, 0, 1], 0).into());
        let stdout = server.0.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            BufReader::new(stdout).read_line(&mut line).unwrap();
            let _ = tx.send(line);
        });
        let line = rx.recv_timeout(TIMEOUT).expect("startup timed out");
        server.1 = line
            .trim()
            .strip_prefix("Listening on http://")
            .expect("no readiness message")
            .parse()
            .unwrap();
        assert_eq!(server.1.ip(), std::net::Ipv4Addr::LOCALHOST);
        server
    }
}

struct Response {
    status: u16,
    headers: String,
    body: String,
}

impl Response {
    fn json(&self) -> Value {
        assert!(self.headers.contains("content-type: application/json"));
        serde_json::from_str(&self.body).unwrap()
    }
}

fn send(addr: SocketAddr, target: &str, headers: &str, body: &str) -> Response {
    let mut socket = TcpStream::connect_timeout(&addr, TIMEOUT).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    socket.set_write_timeout(Some(TIMEOUT)).unwrap();
    let framing = if headers.contains("Transfer-Encoding:") {
        String::new()
    } else {
        format!("Content-Length: {}\r\n", body.len())
    };
    let request = format!(
        "{target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{headers}{framing}\r\n{body}"
    );
    socket.write_all(request.as_bytes()).unwrap();
    let mut raw = String::new();
    socket.read_to_string(&mut raw).unwrap();
    let (headers, body) = raw.split_once("\r\n\r\n").expect("missing HTTP response");
    Response {
        status: headers.split_whitespace().nth(1).unwrap().parse().unwrap(),
        headers: headers.to_ascii_lowercase(),
        body: body.into(),
    }
}

#[test]
fn reporting_is_stateless() {
    let server = Server::start(EXAMPLE);
    check_reporting(server.1);
}

fn check_reporting(addr: SocketAddr) {
    let poll = || send(addr, "GET /reports/R-001", "", "");
    assert_eq!(
        poll().json(),
        json!({"technical":"PENDING","validation":"PENDING"})
    );
    for body in [
        include_str!("../examples/report.json"),
        r#"{ "parties":2, "trade":"T-001" }"#,
    ] {
        let res = send(
            addr,
            "POST /reports",
            "Content-Type: application/json\r\n",
            body,
        );
        assert_eq!(res.status, 201);
        assert_eq!(res.json(), json!({"reference":"R-001"}));
    }
    for body in [
        "",
        "null",
        r#"{"trade":"T-001","parties":"2"}"#,
        r#"{"trade":"T-001","parties":2,"extra":false}"#,
    ] {
        let res = send(addr, "POST /reports", "", body);
        assert_eq!(res.status, 422);
        assert_eq!(res.json()["error"], "unexpected_report");
    }
    let invalid = send(addr, "POST /reports", "", "{");
    assert_eq!(invalid.status, 400);
    assert_eq!(invalid.json()["error"], "invalid_json");
    assert_eq!(poll().json()["technical"], "PENDING");
    assert_eq!(
        send(
            addr,
            "GET /reports/R-001?outcome=accepted&outcome=accepted",
            "",
            ""
        )
        .json()["technical"],
        "PENDING"
    );
    thread::scope(|scope| {
        for i in 0..12 {
            scope.spawn(move || {
                let (selector, header, status, expected) = match i % 3 {
                    0 => ("accepted", "", 200, "ACCEPTED"),
                    1 => ("rejected", "", 200, "REJECTED"),
                    _ => (
                        "accepted",
                        "X-Test-Case: outage\r\n",
                        503,
                        "temporarily_unavailable",
                    ),
                };
                let res = send(
                    addr,
                    &format!("GET /reports/R-001?outcome={selector}"),
                    header,
                    "",
                );
                assert_eq!(res.status, status);
                assert_eq!(
                    res.json()[if status == 200 { "validation" } else { "error" }],
                    expected
                );
            });
        }
    });
}

#[test]
fn exact_matching_and_declaration_order() {
    let server = Server::start("tests/fixtures/matching.yaml");
    check_matching(server.1);
}

fn check_matching(addr: SocketAddr) {
    let target = "POST /check?empty&key=a+b%2B&extra=ok";
    let header = "x-MODE: Strict\r\n";
    let body = r#"{"enabled":true,"items":[1,2]}"#;
    let both = send(addr, target, header, body);
    assert_eq!(both.status, 200);
    assert_eq!(both.body, "null");
    for (headers, json) in [
        ("x-mode: Strict\r\nX-Mode: Strict\r\n", body),
        ("x-mode: strict\r\n", body),
        ("", body),
        (header, r#"{"enabled":true,"items":[2,1]}"#),
    ] {
        let res = send(addr, target, headers, json);
        assert_eq!(res.status, 204);
        assert!(res.body.is_empty());
    }
    assert_eq!(send(addr, "POST /check", "", "null").status, 202);
    let miss = send(addr, "POST /check", "", "");
    assert_eq!(miss.status, 404);
    assert_eq!(miss.json()["error"], "no_matching_rule");
    for bad in ["%FF", "%zz", "%"] {
        let res = send(addr, &format!("POST /check?key={bad}"), header, body);
        assert_eq!(res.status, 400);
        assert_eq!(res.json()["error"], "invalid_query");
    }
}

#[test]
fn path_and_method_errors() {
    let server = Server::start("tests/fixtures/matching.yaml");
    for path in ["/Check", "/check/", "/%63heck", "/unknown"] {
        let res = send(server.1, &format!("GET {path}"), "", "");
        assert_eq!(res.status, 404);
        assert_eq!(res.json()["error"], "route_not_found");
    }
    for method in ["PUT", "OPTIONS", "HEAD"] {
        let res = send(server.1, &format!("{method} /check"), "", "");
        assert_eq!(res.status, 405);
        assert!(res.headers.contains("allow: get, post"));
        if method == "HEAD" {
            assert!(res.body.is_empty());
        } else {
            assert_eq!(res.json()["error"], "method_not_allowed");
        }
    }
}

#[test]
fn size_limits_include_chunked_input() {
    let server = Server::start(EXAMPLE);
    let target = "GET /reports/R-001";
    let body = "a".repeat(MAX_BYTES);
    assert_eq!(send(server.1, target, "", &body).status, 200);
    let too_large = format!("{body}b");
    let chunked = format!("{:x}\r\n{body}\r\n1\r\nb\r\n0\r\n\r\n", body.len());
    for res in [
        send(server.1, target, "", &too_large),
        send(server.1, target, "Transfer-Encoding: chunked\r\n", &chunked),
    ] {
        assert_eq!(res.status, 413);
        assert_eq!(res.json()["error"], "body_too_large");
    }
}

#[test]
fn bind_requires_an_ipv4_address() {
    let out = Command::new(env!("CARGO_BIN_EXE_bis"))
        .args(["--config", EXAMPLE, "--bind", "invalid-address"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--bind"));
}

#[test]
fn validation_precedes_binding() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    for (config, reason) in [
        ("tests/fixtures/duplicate.yaml", "duplicate.yaml"),
        (EXAMPLE, "cannot bind"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_bis"))
            .args(["--config", config, "--port", &port])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains(reason));
    }
}
