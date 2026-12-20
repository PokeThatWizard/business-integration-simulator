//! One bounded, non-redirecting HTTP/1 attempt to a configured local receiver.
use axum::http::{Request, Uri};
use http_body_util::Full;
use hyper::{body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use std::{net::Ipv4Addr, time::Duration};
use tokio::{net::TcpStream, time::timeout};

#[derive(Clone, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct Target {
    port: u16,
    path: String,
}

impl TryFrom<String> for Target {
    type Error = &'static str;
    fn try_from(raw: String) -> Result<Self, Self::Error> {
        let invalid = "webhook must be http://127.0.0.1:PORT/path without query or fragment";
        let uri = raw.parse::<Uri>().map_err(|_| invalid)?;
        let port = uri.port_u16().filter(|p| *p > 0).ok_or(invalid)?;
        let path = uri.path();
        if path.len() > 512
            || !path.starts_with('/')
            || path.starts_with("//")
            || raw != format!("http://127.0.0.1:{port}{path}")
        {
            return Err(invalid);
        }
        Ok(Self {
            port,
            path: path.into(),
        })
    }
}

#[derive(Serialize)]
pub(crate) struct Notice {
    pub instance_id: u64,
    pub generation: u64,
    pub event: String,
    pub key: String,
    pub time_ms: u64,
    #[serde(skip)]
    pub target: Target,
}

async fn send(notice: &Notice) -> Option<u16> {
    let target = &notice.target;
    let request = Request::post(&target.path)
        .header("Host", format!("127.0.0.1:{}", target.port))
        .header("Content-Type", "application/json")
        .header("Connection", "close")
        .body(Full::new(Bytes::from(serde_json::to_vec(notice).ok()?)))
        .ok()?;
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, target.port))
        .await
        .ok()?;
    let (mut client, connection) = http1::handshake(TokioIo::new(stream)).await.ok()?;
    let response = client.send_request(request);
    tokio::pin!(response);
    // Drive both futures here so a timeout or worker cancellation drops the socket.
    let response = tokio::select! {
        result=&mut response=>result,
        _=connection=>response.await,
    };
    Some(response.ok()?.status().as_u16())
}

pub(crate) async fn deliver(notice: &Notice) -> (u16, &'static str) {
    match timeout(Duration::from_secs(2), send(notice)).await {
        Ok(Some(status @ 200..=299)) => (status, "delivered"),
        Ok(Some(status)) => (status, "webhook_rejected"),
        Ok(None) => (502, "webhook_failed"),
        Err(_) => (504, "webhook_timeout"),
    }
}
