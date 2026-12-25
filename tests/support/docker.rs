//! Opt-in tests exercise the locally built image without pulling or pushing it.
use super::{TIMEOUT, check_matching, check_reporting};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    process::Command,
    thread,
    time::{Duration, Instant},
};

const IMAGE: &str = concat!("bis:", env!("CARGO_PKG_VERSION"));

fn docker(args: &[&str]) -> String {
    let output = Command::new("docker")
        .args(args)
        .output()
        .expect("run Docker CLI");
    assert!(
        output.status.success(),
        "docker {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

struct Container(String);

impl Drop for Container {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "--force", &self.0])
            .output();
    }
}

impl Container {
    fn start(fixture: Option<&str>) -> Self {
        Self::run(fixture, &[])
    }

    fn run(fixture: Option<&str>, options: &[&str]) -> Self {
        Self::mounted(fixture, options, None)
    }

    fn mounted(fixture: Option<&str>, options: &[&str], volume: Option<&str>) -> Self {
        let mut args = vec![
            "run",
            "--pull=never",
            "--detach",
            "--init",
            "--read-only",
            "--publish",
            "127.0.0.1::8080",
        ];
        let mount;
        if let Some(name) = fixture {
            let path = std::env::current_dir()
                .unwrap()
                .join("tests/fixtures")
                .join(name);
            mount = format!(
                "type=bind,source={},target=/etc/bis/scenario.yaml,readonly",
                path.display()
            );
            args.extend(["--mount", &mount]);
        }
        if let Some(volume) = volume {
            args.extend(["--mount", volume]);
        }
        args.push(IMAGE);
        args.extend_from_slice(options);
        Self(docker(&args))
    }

    fn address(&self) -> SocketAddr {
        let addr: SocketAddr = docker(&["port", &self.0, "8080/tcp"]).parse().unwrap();
        assert_eq!(addr.ip(), std::net::Ipv4Addr::LOCALHOST);
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if docker(&["logs", &self.0]).contains("Listening on http://0.0.0.0:8080")
                && TcpStream::connect_timeout(&addr, Duration::from_secs(1)).is_ok()
            {
                return addr;
            }
            assert!(Instant::now() < deadline, "container did not become ready");
            thread::sleep(Duration::from_millis(100));
        }
    }
}

#[test]
#[ignore = "requires a local Docker engine and built bis image"]
fn image_contract() {
    // The pinned Linux image must reproduce the native starter without networking.
    let output = docker(&[
        "run",
        "--pull=never",
        "--rm",
        "--network",
        "none",
        "--read-only",
        "--tmpfs",
        "/tmp",
        "--entrypoint",
        "/bin/sh",
        IMAGE,
        "-ec",
        "bis init /tmp/a; bis package /tmp/a --output /tmp/a.bisproj; sha256sum /tmp/a.bisproj; bis test /tmp/a.bisproj --allow-transform fees@1:06102c2c0d7bea63a6bd2723bbfa633c8b2bf59b721dc30ef2e50beb242a7e39",
    ]);
    let (digest, report) = output.split_once('\n').unwrap();
    assert_eq!(
        digest.split_whitespace().next(),
        Some("c40a30153d2860ee837a4b4cb62bd9b3ff926c578f5cfaf4dfcd3a83cf77e113")
    );
    let result: serde_json::Value = serde_json::from_str(report).unwrap();
    assert_eq!(result["passed"], true);
    assert_eq!(result["results"][0]["steps"].as_array().unwrap().len(), 10);
    assert_eq!(
        docker(&["image", "inspect", "--format", "{{.Config.User}}", IMAGE]),
        "10001:10001"
    );
    let (policy, headers) = super::shared::setup();
    let dir = super::workspace::Temp::new("container");
    std::fs::write(dir.path(), policy.to_string()).unwrap();
    let mount = format!(
        "type=bind,source={},target=/etc/bis/policy.json,readonly",
        dir.path()
    );
    let shared = Container::mounted(
        None,
        &[
            "--config",
            "/etc/bis/authentication.yaml",
            "--shared",
            "/etc/bis/policy.json",
        ],
        Some(&mount),
    );
    let addr = shared.address();
    assert_eq!(
        super::send(addr, "POST /admin/v1/instances", "", "").status,
        401
    );
    assert_eq!(
        super::send(addr, "POST /admin/v1/instances", &headers[2], "").status,
        201
    );
    // Hold a body after admission. SIGTERM must drain the request before exit.
    let mut socket = TcpStream::connect_timeout(&addr, TIMEOUT).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    write!(socket,"POST /instances/1/reports HTTP/1.1\r\nHost: localhost\r\n{}X-API-Key: demo-key\r\nContent-Length: 2\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n",headers[2]).unwrap();
    let mut interim = [0; 25];
    socket.read_exact(&mut interim).unwrap();
    assert_eq!(&interim, b"HTTP/1.1 100 Continue\r\n\r\n");
    docker(&["kill", "--signal=TERM", &shared.0]);
    socket.write_all(b"{}").unwrap();
    let mut result = String::new();
    socket.read_to_string(&mut result).unwrap();
    assert!(result.starts_with("HTTP/1.1 202 "), "{result}");
    docker(&["stop", "--time", "12", &shared.0]);
    assert_eq!(
        docker(&["inspect", "--format", "{{.State.ExitCode}}", &shared.0]),
        "0"
    );
    drop(shared);
    let bundled = Container::start(None);
    check_reporting(bundled.address());
    let mounted = Container::start(Some("matching.yaml"));
    check_matching(mounted.address());

    let managed = Container::run(None, &["--config", "/etc/bis/stateful.yaml"]);
    super::managed::check_lifecycle(managed.address());

    let workflow = Container::run(None, &["--config", "/etc/bis/workflow.yaml"]);
    super::workflow::check_workflows(workflow.address());
    let messages = Container::run(None, &["--config", "/etc/bis/messaging.yaml"]);
    super::messaging::check(messages.address());
    let rules = Container::run(None, &["--config", "/etc/bis/rules.yaml"]);
    super::rules::check(rules.address());
    let references = Container::run(
        None,
        &[
            "--config",
            "/etc/bis/references.yaml",
            "--allow-transform",
            "fixed_reference@1",
        ],
    );
    super::transforms::check(references.address());
    let fees = Container::run(
        None,
        &[
            "--config",
            "/etc/bis/fees.yaml",
            "--script",
            "/etc/bis/fees-v1.bis",
        ],
    );
    super::scripts::check(fees.address());

    let dashboard = Container::run(
        None,
        &[
            "--config",
            "/etc/bis/workflow.yaml",
            "--openapi",
            "/etc/bis/reporting.openapi.yaml",
            "--dashboard",
        ],
    );
    super::dashboard::check_dashboard(dashboard.address());
    super::designer::check_designer(dashboard.address());

    let imported = Container::run(None, &["--config", "/etc/bis/imported.json"]);
    super::contract::check_imported(imported.address());
    let strict = Container::run(
        None,
        &[
            "--config",
            "/etc/bis/workflow.yaml",
            "--openapi",
            "/etc/bis/reporting.openapi.yaml",
            "--strict",
        ],
    );
    super::contract::check_strict(strict.address());

    let retries = Container::run(None, &["--config", "/etc/bis/resilience.yaml"]);
    super::resilience::exercise(retries.address());
    volume_restart();
    let invalid = Container::start(Some("duplicate.yaml"));
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let state = docker(&[
            "inspect",
            "--format",
            "{{.State.Status}} {{.State.ExitCode}}",
            &invalid.0,
        ]);
        if state.starts_with("exited") {
            assert_eq!(state, "exited 1");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "invalid scenario did not terminate"
        );
        thread::sleep(Duration::from_millis(100));
    }
    let logs = Command::new("docker")
        .args(["logs", &invalid.0])
        .output()
        .unwrap();
    assert!(logs.status.success());
    assert!(logs.stdout.is_empty());
    let diagnostic = String::from_utf8_lossy(&logs.stderr);
    assert!(
        diagnostic.contains("/etc/bis/scenario.yaml"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("duplicate mapping key"), "{diagnostic}");
}

struct Volume(String);

impl Drop for Volume {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["volume", "rm", &self.0])
            .output();
    }
}

fn volume_restart() {
    let volume = Volume(docker(&["volume", "create"]));
    let mount = format!("type=volume,source={},target=/var/lib/bis", volume.0);
    let start = || {
        Container::mounted(
            None,
            &[
                "--config",
                "/etc/bis/workflow.yaml",
                "--database",
                "/var/lib/bis/test.sqlite",
            ],
            Some(&mount),
        )
    };
    let container = start();
    let addr = container.address();
    super::managed::call(addr, "POST /admin/v1/instances", "", 201);
    super::managed::call(addr, "POST /instances/1/reports", "{}", 201);
    drop(container);
    let restored = start();
    let result = super::managed::call(restored.address(), "GET /admin/v1/instances/1", "", 200);
    assert_eq!(result["records"], 1);
    assert_eq!(result["workflow"]["pending"], 2);
}
