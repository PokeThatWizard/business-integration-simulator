//! Operator policy and bounded admission. Credentials never enter the scenario.
use crate::{actions::Failure, instances::timestamp, webhook};
use axum::http::HeaderMap;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn fingerprint(key: &[u8]) -> String {
    hex(digest::digest(&digest::SHA256, key).as_ref())
}

pub fn generate_key() -> Result<(String, String), String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "key generation failed")?;
    let key = hex(&bytes);
    let hash = fingerprint(key.as_bytes());
    Ok((key, hash))
}

pub(crate) fn valid_name(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Role {
    Admin,
    Developer,
    Tester,
    Viewer,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct User {
    pub name: String,
    pub role: Role,
    #[serde(skip_serializing)]
    key_sha256: String,
    #[serde(skip, default = "request_slots")]
    pub slots: tokio::sync::Semaphore,
}

fn request_slots() -> tokio::sync::Semaphore {
    tokio::sync::Semaphore::new(8)
}

impl User {
    pub fn designer(&self) -> bool {
        matches!(self.role, Role::Admin | Role::Developer)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    users: Vec<User>,
    instances_per_user: usize,
    requests_per_minute: u32,
    instance_ttl_seconds: u32,
    #[serde(default)]
    destinations: Vec<webhook::Endpoint>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Access {
    pub owner: String,
    pub readers: BTreeSet<String>,
    pub expires_ms: u64,
}

impl Access {
    pub fn owner(&self, user: &User) -> bool {
        user.role == Role::Admin || self.owner == user.name
    }
    pub fn visible(&self, user: &User) -> bool {
        self.owner(user) || self.readers.contains(&user.name)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grant {
    pub readers: BTreeSet<String>,
}

#[derive(Serialize, Clone)]
pub(crate) struct Audit {
    time_ms: u64,
    user: Option<String>,
    operation: &'static str,
    instance_id: Option<u64>,
    status: u16,
}

pub(crate) struct Shared {
    users: BTreeMap<String, User>,
    pub destinations: Arc<webhook::Destinations>,
    pub limit: usize,
    rpm: u32,
    ttl_ms: u64,
    windows: Mutex<BTreeMap<String, (Instant, u32)>>,
    audit: Mutex<VecDeque<Audit>>,
}

impl Shared {
    pub fn load(text: &str) -> Result<Self, String> {
        if text.len() > crate::MAX_BYTES {
            return Err("shared policy too large".into());
        }
        // Never echo malformed policy content or secret material.
        let p: Policy = serde_json::from_str(text).map_err(|_| "invalid shared policy")?;
        if !(1..=64).contains(&p.users.len())
            || !p.users.iter().any(|u| u.role == Role::Admin)
            || !(1..=32).contains(&p.instances_per_user)
            || !(1..=60000).contains(&p.requests_per_minute)
            || !(1..=2592000).contains(&p.instance_ttl_seconds)
            || p.destinations.len() > 32
        {
            return Err("invalid shared limits or missing admin".into());
        }
        let mut users = BTreeMap::new();
        let mut names = BTreeSet::new();
        for user in p.users {
            if !valid_name(&user.name)
                || !names.insert(user.name.clone())
                || !is_hex(user.key_sha256.as_bytes())
                || users.insert(user.key_sha256.clone(), user).is_some()
            {
                return Err("invalid or duplicate shared account".into());
            }
        }
        let destinations = Arc::new(webhook::compile(p.destinations)?);
        Ok(Self {
            users,
            destinations,
            limit: p.instances_per_user,
            rpm: p.requests_per_minute,
            ttl_ms: u64::from(p.instance_ttl_seconds) * 1000,
            windows: Mutex::default(),
            audit: Mutex::default(),
        })
    }

    pub fn authenticate(&self, headers: &HeaderMap) -> Result<&User, Failure> {
        let denied = || Failure(401, "invalid_key");
        let mut keys = headers.get_all("x-bis-key").iter();
        let key = keys.next().ok_or_else(denied)?.as_bytes();
        if keys.next().is_some() || !is_hex(key) {
            return Err(denied());
        }
        self.users.get(&fingerprint(key)).ok_or_else(denied)
    }

    pub fn admit(&self, user: &User) -> Result<(), Failure> {
        let mut windows = self
            .windows
            .lock()
            .map_err(|_| Failure(503, "access_unavailable"))?;
        let now = Instant::now();
        let window = windows.entry(user.name.clone()).or_insert((now, 0));
        if now.duration_since(window.0) >= Duration::from_secs(60) {
            *window = (now, 0)
        }
        if window.1 >= self.rpm {
            return Err(Failure(429, "rate_limit"));
        }
        window.1 += 1;
        Ok(())
    }

    pub fn access(&self, user: &User) -> Access {
        Access {
            owner: user.name.clone(),
            readers: BTreeSet::new(),
            expires_ms: timestamp().saturating_add(self.ttl_ms),
        }
    }

    pub fn validate(&self, grant: &Grant) -> Result<(), Failure> {
        if grant.readers.len() > 64
            || grant
                .readers
                .iter()
                .any(|name| !self.users.values().any(|u| &u.name == name))
        {
            return Err(Failure(400, "invalid_readers"));
        }
        Ok(())
    }

    pub fn session(&self, user: &User) -> serde_json::Value {
        let users: Vec<_> = self
            .users
            .values()
            .filter(|_| user.role == Role::Admin)
            .collect();
        serde_json::json!({"shared":true,"user":user,"users":users,"instances_per_user":self.limit,
            "requests_per_minute":self.rpm,"instance_ttl_seconds":self.ttl_ms/1000})
    }

    pub fn log(
        &self,
        user: Option<&User>,
        operation: &'static str,
        instance_id: Option<u64>,
        status: u16,
    ) {
        if let Ok(mut audit) = self.audit.lock() {
            if audit.len() >= 256 {
                audit.pop_front();
            }
            audit.push_back(Audit {
                time_ms: timestamp(),
                user: user.map(|u| u.name.clone()),
                operation,
                instance_id,
                status,
            });
        }
    }

    pub fn audit(&self) -> Result<VecDeque<Audit>, Failure> {
        Ok(self
            .audit
            .lock()
            .map_err(|_| Failure(503, "audit_unavailable"))?
            .clone())
    }
}

fn is_hex(s: &[u8]) -> bool {
    s.len() == 64
        && s.iter()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
