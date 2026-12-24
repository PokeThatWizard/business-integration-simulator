//! Fixed-cardinality counters and optional bounded, best-effort JSON output.
use serde::Serialize;
use std::{
    io::Write,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{self, SyncSender},
    },
};

#[derive(Serialize)]
pub(crate) struct Observation {
    pub kind: &'static str,
    pub instance_id: u64,
    pub generation: u64,
    pub sequence: u64,
    pub origin_sequence: Option<u64>,
    pub timestamp_ms: u64,
    pub status: u16,
    pub outcome: &'static str,
}

#[derive(Default)]
pub(crate) struct Diagnostics {
    pub metrics: bool,
    sender: Option<SyncSender<String>>,
    requests: AtomicU64,
    errors: AtomicU64,
    retries: AtomicU64,
    dropped: AtomicU64,
}

impl Diagnostics {
    pub fn new(metrics: bool, json: bool) -> Result<Self, String> {
        let mut result = Self {
            metrics,
            ..Self::default()
        };
        if json {
            let (tx, rx) = mpsc::sync_channel::<String>(1024);
            std::thread::Builder::new()
                .name("diagnostics".into())
                .spawn(move || {
                    for line in rx {
                        let _ = writeln!(std::io::stderr(), "{line}");
                    }
                })
                .map_err(|e| e.to_string())?;
            result.sender = Some(tx);
        }
        Ok(result)
    }

    pub fn json(&self) -> bool {
        self.sender.is_some()
    }

    fn emit(&self, value: impl Serialize) {
        if let Some(tx) = &self.sender
            && let Ok(line) = serde_json::to_string(&value)
            && tx.try_send(line).is_err()
        {
            self.dropped.fetch_add(1, Relaxed);
        }
    }

    pub fn request(&self, operation: &'static str, status: u16) {
        if self.metrics {
            self.requests.fetch_add(1, Relaxed);
            if status >= 400 {
                self.errors.fetch_add(1, Relaxed);
            }
        }
        if self.json() {
            self.emit(
                serde_json::json!({"kind":"http","operation":operation,"status":status,
                "timestamp_ms":crate::instances::timestamp()}),
            );
        }
    }

    pub fn committed(&self, entry: Observation) {
        if entry.outcome == "webhook_retry" {
            self.retries.fetch_add(1, Relaxed);
        }
        self.emit(entry);
    }

    pub fn render(&self, active: usize, pending: usize, queued: usize) -> String {
        let mut result = String::new();
        for (name, kind, value) in [
            (
                "http_requests_total",
                "counter",
                self.requests.load(Relaxed),
            ),
            ("http_errors_total", "counter", self.errors.load(Relaxed)),
            (
                "webhook_retries_total",
                "counter",
                self.retries.load(Relaxed),
            ),
            ("log_dropped_total", "counter", self.dropped.load(Relaxed)),
            ("active_instances", "gauge", active as u64),
            ("pending_events", "gauge", pending as u64),
            ("queued_webhooks", "gauge", queued as u64),
        ] {
            result.push_str(&format!("# TYPE bis_{name} {kind}\nbis_{name} {value}\n"));
        }
        result
    }
}
