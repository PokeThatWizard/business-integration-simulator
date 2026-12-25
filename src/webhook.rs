//! Bounded HTTP/1 delivery to loopback or a pinned, operator-approved TLS peer.
use axum::http::{HeaderValue, Request, Uri};
use http_body_util::Full;
use hyper::{body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{net::TcpStream, time::timeout};
use tokio_rustls::{
    TlsConnector,
    rustls::{
        ClientConfig, RootCertStore,
        pki_types::{CertificateDer, ServerName},
    },
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Endpoint {
    name: String,
    url: String,
    address: IpAddr,
    attempts: u8,
    backoff_ms: u64,
    timeout_ms: u64,
    bearer_env: Option<String>,
    ca_der: Option<String>,
    #[serde(default)]
    payload: BTreeMap<String, String>,
}

pub(crate) type Destinations = BTreeMap<String, Destination>;

pub(crate) struct Destination {
    host: String,
    path: String,
    address: SocketAddr,
    server: ServerName<'static>,
    connector: TlsConnector,
    bearer: Option<HeaderValue>,
    payload: BTreeMap<String, String>,
    attempts: u8,
    backoff_ms: u64,
    timeout_ms: u64,
}

pub(crate) fn compile(endpoints: Vec<Endpoint>) -> Result<Destinations, String> {
    let mut result = BTreeMap::new();
    for e in endpoints {
        let invalid = "invalid HTTPS destination";
        let uri = e.url.parse::<Uri>().map_err(|_| invalid)?;
        let port = uri.port_u16().filter(|p| *p > 0).ok_or(invalid)?;
        let host = uri.host().ok_or(invalid)?;
        let path = uri.path();
        if !crate::access::valid_name(&e.name)
            || result.contains_key(&e.name)
            || e.url != format!("https://{host}:{port}{path}")
            || !path.starts_with('/')
            || path.starts_with("//")
            || path.len() > 512
            || !(1..=5).contains(&e.attempts)
            || !(10..=5000).contains(&e.backoff_ms)
            || !(100..=10000).contains(&e.timeout_ms)
            || e.payload.len() > 16
            || e.payload
                .iter()
                .any(|(k, v)| !crate::access::valid_name(k) || v.len() > 256)
            || e.address.is_unspecified()
            || e.address.is_multicast()
        {
            return Err(invalid.into());
        }
        let server = ServerName::try_from(host.to_owned()).map_err(|_| invalid)?;
        let mut roots = RootCertStore::empty();
        if let Some(file) = e.ca_der {
            let bytes = std::fs::read(file).map_err(|_| "cannot read destination CA")?;
            roots
                .add(CertificateDer::from(bytes))
                .map_err(|_| "invalid destination CA")?;
        } else {
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        }
        #[expect(
            deprecated,
            reason = "ring provides conventional TLS on both supported build hosts without CMake"
        )]
        let config = ClientConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|_| invalid)?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let bearer = if let Some(var) = e.bearer_env {
            if !crate::access::valid_name(&var) {
                return Err(invalid.into());
            }
            let token = std::env::var(var).map_err(|_| "missing destination credential")?;
            if token.is_empty()
                || token.len() > 4096
                || !token.bytes().all(|b| b.is_ascii_graphic())
            {
                return Err(invalid.into());
            }
            let mut value =
                HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| invalid)?;
            value.set_sensitive(true);
            Some(value)
        } else {
            None
        };
        result.insert(
            e.name,
            Destination {
                host: format!("{host}:{port}"),
                path: path.into(),
                address: SocketAddr::new(e.address, port),
                server,
                connector: TlsConnector::from(Arc::new(config)),
                bearer,
                payload: e.payload,
                attempts: e.attempts,
                timeout_ms: e.timeout_ms,
                backoff_ms: e.backoff_ms,
            },
        );
    }
    Ok(result)
}

#[derive(Clone, Deserialize)]
#[serde(try_from = "String")]
pub(crate) enum Target {
    Local { port: u16, path: String },
    Named(String),
}

impl Target {
    pub fn approved(&self, destinations: Option<&Destinations>) -> bool {
        match (self, destinations) {
            (Self::Local { .. }, None) => true,
            (Self::Named(name), Some(approved)) => approved.contains_key(name),
            _ => false,
        }
    }
}

impl TryFrom<String> for Target {
    type Error = &'static str;
    fn try_from(raw: String) -> Result<Self, Self::Error> {
        if let Some(name) = raw
            .strip_prefix("destination:")
            .filter(|s| crate::access::valid_name(s))
        {
            return Ok(Self::Named(name.into()));
        }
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
        Ok(Self::Local {
            port,
            path: path.into(),
        })
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct Notice {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    #[serde(skip)]
    pub origin: Option<u64>,
    pub instance_id: u64,
    pub generation: u64,
    pub event: String,
    pub key: String,
    pub time_ms: u64,
    #[serde(skip)]
    pub target: Target,
}

impl Notice {
    fn payload(&self, d: &Destination) -> Option<Vec<u8>> {
        if d.payload.is_empty() {
            return serde_json::to_vec(self).ok();
        }
        let fields = serde_json::to_value(self).ok()?;
        let body: BTreeMap<_, _> = d
            .payload
            .iter()
            .map(|(k, v)| {
                let value = v
                    .strip_prefix('$')
                    .and_then(|name| fields.get(name))
                    .cloned()
                    .unwrap_or_else(|| v.clone().into());
                (k, value)
            })
            .collect();
        serde_json::to_vec(&body).ok()
    }
}

async fn send(notice: &Notice, destination: Option<&Destination>) -> Option<u16> {
    let request = Request::builder()
        .method("POST")
        .header("Content-Type", "application/json")
        .header("Connection", "close");
    match (&notice.target, destination) {
        (Target::Local { port, path }, None) => {
            let req = request
                .uri(path)
                .header("Host", format!("127.0.0.1:{port}"))
                .body(Full::new(Bytes::from(serde_json::to_vec(notice).ok()?)))
                .ok()?;
            let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, *port))
                .await
                .ok()?;
            exchange(stream, req).await
        }
        (Target::Named(_), Some(d)) => {
            let mut request = request.uri(&d.path).header("Host", &d.host);
            if let Some(value) = &d.bearer {
                request = request.header("Authorization", value);
            }
            let req = request
                .body(Full::new(Bytes::from(notice.payload(d)?)))
                .ok()?;
            let tcp = TcpStream::connect(d.address).await.ok()?;
            let stream = d.connector.connect(d.server.clone(), tcp).await.ok()?;
            exchange(stream, req).await
        }
        _ => None,
    }
}

async fn exchange(
    stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    request: Request<Full<Bytes>>,
) -> Option<u16> {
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

pub(crate) async fn deliver(
    notice: &Notice,
    destinations: Option<&Destinations>,
    attempt: u8,
) -> ((u16, &'static str), Option<Duration>) {
    let d = match (&notice.target, destinations) {
        (Target::Local { .. }, None) => None,
        (Target::Named(name), Some(all)) if all.contains_key(name) => all.get(name),
        _ => return ((403, "webhook_denied"), None),
    };
    let deadline = Duration::from_millis(d.map_or(2000, |d| d.timeout_ms));
    let result = match timeout(deadline, send(notice, d)).await {
        Ok(Some(status @ 200..=299)) => (status, "delivered"),
        Ok(Some(status)) => (status, "webhook_rejected"),
        Ok(None) => (502, "webhook_failed"),
        Err(_) => (504, "webhook_timeout"),
    };
    if let Some(d) = d
        && matches!(result.0, 408 | 429 | 500..=599)
    {
        if attempt >= d.attempts {
            return ((result.0, "webhook_exhausted"), None);
        }
        let delay = Duration::from_millis(d.backoff_ms << (attempt - 1));
        return ((result.0, "webhook_retry"), Some(delay));
    }
    (result, None)
}
