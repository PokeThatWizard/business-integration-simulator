use super::{Server, managed::call};
use serde_json::json;
use std::net::SocketAddr;

const CONFIG: &str = "examples/reporting-workflow.yaml";
const CONTROL: &str = "POST /admin/v1/instances/1/controls";
const CREATE: &str = "POST /admin/v1/instances";
const RESET: &str = "POST /admin/v1/instances/1/reset";
const HISTORY: &str = "GET /admin/v1/instances/1/interactions";

#[test]
fn independent_workflows() {
    let server = Server::start(CONFIG);
    check_workflows(server.1);
}

pub(super) fn check_workflows(addr: SocketAddr) {
    let create = || call(addr, CREATE, "", 201);
    let submit = |suffix: &str| {
        call(
            addr,
            &format!("POST /instances/1/reports{suffix}"),
            r#"{"trade":"T"}"#,
            201,
        )
    };
    let advance = |ms| call(addr, CONTROL, &json!({"advance_ms":ms}).to_string(), 200);
    let batch = || call(addr, "GET /instances/1/reports", "", 200);
    let poll = "GET /instances/1/reports/1?simulate=outage";
    assert_eq!(create()["workflow"]["now_ms"], 0);
    create();
    call(addr, "POST /instances/2/reports", "{}", 201);
    for (n, suffix) in ["", "?outcome=reject", "?outcome=hold"].iter().enumerate() {
        assert_eq!(submit(suffix)["reference"], (n + 1).to_string());
    }
    call(addr, poll, "", 503);
    assert_eq!(call(addr, poll, "", 200)["report"]["technical"], "PENDING");
    assert_eq!(advance(4999)["workflow"]["pending"], 5);
    assert_eq!(batch()["1"]["technical"], "PENDING");
    assert_eq!(advance(1)["workflow"]["pending"], 2);
    assert_eq!(batch()["2"]["technical"], "ACCEPTED");
    assert_eq!(advance(10000)["workflow"]["pending"], 0);
    let reports = batch();
    assert_eq!(reports["1"]["validation"], "ACCEPTED");
    assert_eq!(reports["2"]["validation"], "REJECTED");
    assert_eq!(reports["3"]["validation"], "PENDING");
    assert_eq!(
        call(addr, "GET /instances/1/reports/2", "", 200)["correction_required"],
        true
    );
    assert_eq!(
        call(addr, "GET /instances/2/reports", "", 200)["1"]["technical"],
        "PENDING"
    );
    call(
        addr,
        CONTROL,
        include_str!("../../examples/release.json"),
        200,
    );
    assert_eq!(batch()["3"]["validation"], "ACCEPTED");
    let history = call(addr, HISTORY, "", 200);
    let events: Vec<_> = history
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["method"] == "EVENT")
        .map(|v| (&v["rule"], &v["time_ms"]))
        .collect();
    assert_eq!(
        json!(events),
        json!([
            ["technical", 5000],
            ["technical", 5000],
            ["technical", 5000],
            ["accept", 15000],
            ["reject", 15000],
            ["accept", 15000]
        ])
    );
    submit("");
    let instance = call(addr, RESET, "", 200);
    assert_eq!(instance["workflow"]["now_ms"], 0);
    assert_eq!(submit("?outcome=hold")["reference"], "1");
    call(addr, poll, "", 503);
    advance(30000);
    assert_eq!(batch()["1"]["validation"], "PENDING");
    let history = call(addr, HISTORY, "", 200);
    assert_eq!(
        history
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["generation"] == 1 && v["method"] == "EVENT")
            .count(),
        1
    );
}

#[test]
fn malformed_controls_and_overflow_do_not_change_state() {
    let server = Server::start(CONFIG);
    let addr = server.1;
    call(addr, CREATE, "", 201);
    for body in [
        "",
        "{}",
        "[1]",
        r#"{"advance_ms":-1}"#,
        r#"{"advance_ms":null}"#,
        r#"{"advance_ms":1,"advance_ms":2}"#,
        r#"{"advance_ms":0,"trigger":"accept","key":"1"}"#,
    ] {
        call(addr, CONTROL, body, 400);
    }
    call(addr, CONTROL, r#"{"trigger":"technical","key":"1"}"#, 404);
    call(
        addr,
        CONTROL,
        r#"{"trigger":"accept","key":"bad/key"}"#,
        422,
    );
    call(addr, "POST /instances/1/reports", "{}", 201);
    call(addr, CONTROL, r#"{"trigger":"accept","key":"1"}"#, 409);
    assert_eq!(
        call(addr, CONTROL, r#"{"advance_ms":0}"#, 200)["workflow"],
        json!({"clock":"virtual","now_ms":0,"pending":2})
    );
    call(addr, CONTROL, r#"{"advance_ms":18446744073709541615}"#, 200);
    // The first event fits, the second overflows. Both schedules and the ID must roll back.
    assert_eq!(
        call(addr, "POST /instances/1/reports", "{}", 422)["error"],
        "clock_overflow"
    );
    assert_eq!(
        call(addr, CONTROL, r#"{"advance_ms":10001}"#, 422)["error"],
        "clock_overflow"
    );
    assert_eq!(
        call(addr, CONTROL, r#"{"advance_ms":0}"#, 200)["workflow"]["pending"],
        0
    );
    assert_eq!(
        call(addr, "POST /instances/1/reports?outcome=hold", "{}", 201)["reference"],
        "2"
    );
}

#[test]
fn control_body_arriving_after_reset_cannot_advance_a_new_clock() {
    use std::{
        io::{Read, Write},
        net::TcpStream,
    };
    let server = Server::start(CONFIG);
    let addr = server.1;
    call(addr, CREATE, "", 201);
    let mut socket = TcpStream::connect_timeout(&addr, super::TIMEOUT).unwrap();
    socket.set_read_timeout(Some(super::TIMEOUT)).unwrap();
    socket.set_write_timeout(Some(super::TIMEOUT)).unwrap();
    let body = r#"{"advance_ms":15000}"#;
    write!(socket,"{CONTROL} HTTP/1.1\r\nHost: localhost\r\nExpect: 100-continue\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
    let mut interim = [0u8; 25];
    socket.read_exact(&mut interim).unwrap();
    assert_eq!(&interim, b"HTTP/1.1 100 Continue\r\n\r\n");
    call(addr, RESET, "", 200);
    call(addr, "POST /instances/1/reports", "{}", 201);
    socket.write_all(body.as_bytes()).unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 409 "), "{response}");
    assert_eq!(
        call(addr, "GET /admin/v1/instances/1", "", 200)["workflow"]["now_ms"],
        0
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_clock_delivers_once_in_order_and_records_rejection() {
    use axum::{Router, body::Bytes, http::StatusCode, routing::post};
    use tokio::{net::TcpListener, sync::mpsc, time::timeout};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = listener.local_addr().unwrap();
    let (tx, mut rx) = mpsc::channel(4);
    let receiver = Router::new().route(
        "/notify",
        post(move |body: Bytes| {
            let tx = tx.clone();
            async move {
                let item: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let reject = item["event"] == "technical";
                tx.send(item).await.unwrap();
                if reject {
                    StatusCode::SERVICE_UNAVAILABLE
                } else {
                    StatusCode::NO_CONTENT
                }
            }
        }),
    );
    tokio::spawn(async move { axum::serve(listener, receiver).await.unwrap() });
    let config = include_str!("../../examples/reporting-workflow.yaml")
        .replace("clock: virtual", "clock: real")
        .replace(
            "      set:",
            &format!("      webhook: http://{target}/notify\n      set:"),
        )
        .replace("after_ms: 5000", "after_ms: 10")
        .replace("after_ms: 15000", "after_ms: 20");
    let app =
        business_integration_simulator::app(business_integration_simulator::load(&config).unwrap());
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = server.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(server, app).await.unwrap() });
    call(addr, CREATE, "", 201);
    call(addr, CONTROL, r#"{"advance_ms":1}"#, 409);
    call(
        addr,
        "POST /instances/1/reports",
        r#"{"private":"not-for-webhooks"}"#,
        201,
    );
    // No poll or management call is needed to wake the real clock.
    let mut times = vec![];
    for name in ["technical", "accept"] {
        let item = timeout(super::TIMEOUT, rx.recv()).await.unwrap().unwrap();
        times.push(item["time_ms"].as_u64().unwrap());
        assert_eq!(
            item,
            json!({"event":name,"generation":0,"instance_id":1,"key":"1","time_ms":item["time_ms"]})
        );
    }
    assert_eq!(times[1] - times[0], 10);
    let deadline = std::time::Instant::now() + super::TIMEOUT;
    loop {
        let history = call(addr, HISTORY, "", 200);
        let hooks: Vec<_> = history
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["method"] == "WEBHOOK")
            .collect();
        if hooks.len() == 2 {
            assert_eq!(hooks[0]["outcome"], "webhook_rejected");
            assert_eq!(hooks[0]["status"], 503);
            assert_eq!(hooks[1]["outcome"], "delivered");
            assert_eq!(hooks[1]["status"], 204);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{history}");
        tokio::task::yield_now().await;
    }
    assert_eq!(
        call(addr, "GET /instances/1/reports", "", 200)["1"]["validation"],
        "ACCEPTED"
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn concurrent_polls_consume_the_first_attempt_only_once() {
    let server = Server::start(CONFIG);
    let addr = server.1;
    call(addr, CREATE, "", 201);
    call(addr, "POST /instances/1/reports", "{}", 201);
    call(addr, "GET /instances/1/reports/1?simulate=%xx", "", 400);
    let barrier = std::sync::Barrier::new(8);
    let mut statuses = std::thread::scope(|scope| {
        let polls: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    super::send(addr, "GET /instances/1/reports/1?simulate=outage", "", "").status
                })
            })
            .collect();
        polls
            .into_iter()
            .map(|p| p.join().unwrap())
            .collect::<Vec<_>>()
    });
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 200, 200, 200, 200, 200, 200, 503]);
}
