use crate::access::{Access, Grant, Role, Shared, User};
use crate::diagnostics::{Diagnostics, Observation};
use crate::{
    Scenario,
    catalog::{Policy, Revision},
    storage::Store,
};
use crate::{
    actions::{Collections, Failure, Records},
    engine::Reply,
    schema::Warning,
    webhook::{self, Notice},
    workflow::{self, Clock, Control, Job},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{Notify, mpsc},
    task::AbortHandle,
};

#[path = "verification.rs"]
pub(crate) mod verification;

const MAX_INSTANCES: usize = 32;
const MAX_HISTORY: usize = 256;
const NOT_FOUND: Failure = Failure(404, "instance_not_found");
const UNAVAILABLE: Failure = Failure(500, "instance_unavailable");
const EXHAUSTED: Failure = Failure(507, "sequence_exhausted");

type Handle = Arc<Mutex<Option<Instance>>>;

#[derive(Default)]
pub(crate) struct Registry {
    pub diagnostics: Arc<Diagnostics>,
    pub destinations: Option<Arc<webhook::Destinations>>,
    handles: Mutex<Handles>,
    store: Option<Arc<Store>>,
    retention: Retention,
}

#[derive(Default)]
struct Handles {
    sequence: u64,
    live: BTreeMap<u64, Handle>,
}

struct Instance {
    diagnostics: Arc<Diagnostics>,
    observations: Vec<Observation>,
    access: Option<Access>,
    failed: Option<Notice>,
    epoch: Instant,
    offset: u64,
    pinned: Option<Arc<Revision>>,
    store: Option<Arc<Store>>,
    retention: Retention,
    reserved: Vec<(mpsc::OwnedPermit<Notice>, Notice)>,
    workers: Workers,
    scenario: String,
    id: u64,
    generation: u64,
    data: Records,
    sequence: u64,
    history: VecDeque<Interaction>,
}

#[derive(Serialize)]
pub(crate) struct Summary {
    #[serde(skip_serializing_if = "Option::is_none")]
    access: Option<Access>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    redeliverable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    workflow: Option<workflow::Status>,
    scenario: String,
    id: u64,
    base_path: String,
    generation: u64,
    records: usize,
    interactions: u64,
}

#[derive(Serialize)]
pub(crate) struct Snapshot {
    #[serde(skip_serializing_if = "Option::is_none")]
    messages: Option<serde_json::Value>,
    summary: Summary,
    collections: Collections,
    manual_events: BTreeMap<String, String>,
    history: VecDeque<Interaction>,
}

#[derive(Clone, Copy)]
pub(crate) struct Retention {
    pub count: usize,
    pub ttl_ms: Option<u64>,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            count: MAX_HISTORY,
            ttl_ms: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StoredInstance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    access: Option<Access>,
    generation: u64,
    sequence: u64,
    history: VecDeque<Interaction>,
    records: crate::actions::Checkpoint,
    pinned: Option<(u64, String)>,
}

impl Instance {
    fn persist(&self, create: bool) -> Result<(), Failure> {
        if let Some(store) = &self.store {
            let state = StoredInstance {
                access: self.access.clone(),
                generation: self.generation,
                sequence: self.sequence,
                history: self.history.clone(),
                records: self.data.checkpoint()?,
                pinned: self
                    .pinned
                    .as_ref()
                    .map(|r| (r.revision, r.document.clone())),
            };
            let bytes = serde_json::to_vec(&state).map_err(|_| crate::storage::FAILED)?;
            store.save(self.id, bytes, create)?;
        }
        Ok(())
    }

    fn prune(&mut self, now: u64) {
        if let Some(ttl) = self.retention.ttl_ms {
            self.history
                .retain(|e| now.saturating_sub(e.timestamp_ms) < ttl);
        }
        while self.history.len() > self.retention.count {
            self.history.pop_front();
        }
    }

    fn marker(&self) -> (u64, u64, usize, Option<u64>) {
        (
            self.sequence,
            self.generation,
            self.history.len(),
            self.data.flow.as_ref().map(|f| f.now),
        )
    }

    // Business failures can still record attempts. Only a failed storage commit
    // rolls the entire observation back, including due jobs and reserved sends.
    fn transaction<T>(&mut self, action: impl FnOnce(&mut Self) -> T) -> Result<T, Failure> {
        let result = self.commit_state(action)?;
        if self
            .data
            .broker
            .as_ref()
            .is_some_and(|b| b.pending(self.now()).is_some())
        {
            // Admission has committed. A failed handler checkpoint leaves the input pending.
            if self.commit_state(Self::process_inputs).is_err() {
                eprintln!("bis: message handler checkpoint failed");
            }
        }
        Ok(result)
    }

    fn commit_state<T>(&mut self, action: impl FnOnce(&mut Self) -> T) -> Result<T, Failure> {
        let marker = self.marker();
        let prior = self
            .store
            .as_ref()
            .map(|_| (self.data.clone(), self.history.clone(), self.failed.clone()));
        self.prune(timestamp());
        let result = action(self);
        if let Some((data, history, failed)) = prior
            && marker != self.marker()
            && let Err(error) = self.persist(false)
        {
            self.sequence = marker.0;
            self.generation = marker.1;
            self.data = data;
            self.history = history;
            self.failed = failed;
            self.reserved.clear();
            self.observations.clear();
            return Err(error);
        }
        for entry in self.observations.drain(..) {
            self.diagnostics.committed(entry);
        }
        for (permit, notice) in self.reserved.drain(..) {
            permit.send(notice);
        }
        Ok(result)
    }

    fn new(
        id: u64,
        scenario: &str,
        data: Records,
        pinned: Option<Arc<Revision>>,
        registry: &Registry,
    ) -> Self {
        Self {
            diagnostics: registry.diagnostics.clone(),
            observations: Vec::new(),
            access: None,
            failed: None,
            workers: Workers::default(),
            epoch: Instant::now(),
            offset: 0,
            scenario: scenario.into(),
            id,
            generation: 0,
            data,
            sequence: 0,
            history: VecDeque::new(),
            pinned,
            retention: registry.retention,
            store: registry.store.clone(),
            reserved: Vec::new(),
        }
    }

    fn expired(&self) -> bool {
        self.access
            .as_ref()
            .is_some_and(|a| timestamp() >= a.expires_ms)
    }

    fn summary(&self) -> Summary {
        Summary {
            access: self.access.clone(),
            redeliverable: self.failed.is_some(),
            revision: self.pinned.as_ref().map(|r| r.revision),
            workflow: self.data.flow.as_ref().map(|f| f.status()),
            scenario: self.scenario.clone(),
            id: self.id,
            base_path: format!("/instances/{}", self.id),
            generation: self.generation,
            records: self.data.count,
            interactions: self.sequence,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Interaction {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<Warning>,
    #[serde(skip_serializing_if = "Option::is_none")]
    time_ms: Option<u64>,
    correlation_id: String,
    instance_id: u64,
    generation: u64,
    sequence: u64,
    timestamp_ms: u64,
    method: String,
    route: Option<String>,
    rule: Option<String>,
    status: u16,
    outcome: String,
}

pub(crate) fn csv(history: VecDeque<Interaction>) -> Result<String, Failure> {
    let mut output = String::from(
        "correlation_id,instance_id,generation,sequence,timestamp_ms,time_ms,method,route,rule,status,outcome,warnings\r\n",
    );
    for e in history {
        let warnings =
            serde_json::to_string(&e.warnings).map_err(|_| Failure(500, "serialization_failed"))?;
        let cells = [
            e.correlation_id,
            e.instance_id.to_string(),
            e.generation.to_string(),
            e.sequence.to_string(),
            e.timestamp_ms.to_string(),
            e.time_ms.map(|n| n.to_string()).unwrap_or_default(),
            e.method,
            e.route.unwrap_or_default(),
            e.rule.unwrap_or_default(),
            e.status.to_string(),
            e.outcome,
            warnings,
        ];
        for (index, cell) in cells.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            output.push('"');
            if cell.trim_start().starts_with(['=', '+', '-', '@']) {
                output.push('\'');
            }
            output.push_str(&cell.replace('"', "\"\""));
            output.push('"');
        }
        output.push_str("\r\n");
    }
    Ok(output)
}

#[derive(Clone)]
pub(crate) struct Ticket {
    pub pinned: Option<Arc<Revision>>,
    handle: Handle,
    generation: u64,
}

// Workers hold weak handles between operations. Reset drops the entire generation.
#[derive(Default)]
struct Workers {
    wake: Arc<Notify>,
    timer: Option<AbortHandle>,
    sender: Option<mpsc::Sender<Notice>>,
    delivery: Option<AbortHandle>,
}

impl Drop for Workers {
    fn drop(&mut self) {
        for handle in [&self.timer, &self.delivery].into_iter().flatten() {
            handle.abort();
        }
    }
}

type WeakHandle = Weak<Mutex<Option<Instance>>>;

fn current<T>(
    handle: &WeakHandle,
    generation: u64,
    action: impl FnOnce(&mut Instance) -> T,
) -> Option<T> {
    try_current(handle, generation, action)?.ok()
}

fn try_current<T>(
    handle: &WeakHandle,
    generation: u64,
    action: impl FnOnce(&mut Instance) -> T,
) -> Option<Result<T, Failure>> {
    let handle = handle.upgrade()?;
    let mut slot = handle.lock().ok()?;
    let instance = slot
        .as_mut()
        .filter(|i| i.generation == generation && !i.expired())?;
    Some(instance.transaction(action))
}

async fn timer(handle: WeakHandle, generation: u64, wake: Arc<Notify>) {
    loop {
        let Some(delay) = try_current(&handle, generation, |i| {
            i.sync_clock();
            let flow = i.data.flow.as_ref()?;
            Some(flow.deadline()?.saturating_sub(flow.now))
        }) else {
            return;
        };
        // A failed checkpoint leaves the job queued. Back off before retrying.
        match delay.unwrap_or(Some(1000)) {
            None => wake.notified().await,
            Some(ms) => tokio::select! {
                _=wake.notified()=>{},
                _=tokio::time::sleep(Duration::from_millis(ms.min(86_400_000)))=>{},
            },
        }
    }
}

async fn deliveries(
    handle: WeakHandle,
    mut receiver: mpsc::Receiver<Notice>,
    destinations: Option<Arc<webhook::Destinations>>,
) {
    while let Some(notice) = receiver.recv().await {
        for attempt in 1..=5 {
            if current(&handle, notice.generation, |_| ()).is_none() {
                return;
            }
            let (result, delay) = webhook::deliver(&notice, destinations.as_deref(), attempt).await;
            if current(&handle, notice.generation, |i| {
                i.delivery_result(&notice, result);
                if delay.is_none() && !(200..300).contains(&result.0) && destinations.is_some() {
                    i.failed = Some(notice.clone());
                }
            })
            .is_none()
            {
                break;
            }
            let Some(delay) = delay else { break };
            tokio::time::sleep(delay).await;
        }
    }
}

pub(crate) fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

struct Entry<'a> {
    kind: &'static str,
    origin: Option<u64>,
    warnings: Vec<Warning>,
    timestamp_ms: u64,
    time_ms: Option<u64>,
    method: &'a str,
    route: Option<&'a str>,
    rule: Option<&'a str>,
    status: u16,
    outcome: &'static str,
}

impl Instance {
    fn start(&mut self, handle: &Handle, destinations: Option<Arc<webhook::Destinations>>) {
        self.failed = None;
        self.workers = Workers::default();
        self.epoch = Instant::now();
        self.offset = self.data.flow.as_ref().map_or(0, |f| f.now);
        let Some(flow) = &self.data.flow else { return };
        let workers = &mut self.workers;
        if flow.definition.clock == Clock::Real {
            let task = timer(
                Arc::downgrade(handle),
                self.generation,
                workers.wake.clone(),
            );
            workers.timer = Some(tokio::spawn(task).abort_handle());
        }
        if flow.definition.events.values().any(|e| e.webhook.is_some()) {
            let (sender, receiver) = mpsc::channel(64);
            workers.sender = Some(sender);
            workers.delivery = Some(
                tokio::spawn(deliveries(Arc::downgrade(handle), receiver, destinations))
                    .abort_handle(),
            );
        }
    }

    fn sync_clock(&mut self) {
        if self
            .data
            .flow
            .as_ref()
            .is_some_and(|f| f.definition.clock == Clock::Real)
        {
            self.advance(
                self.offset
                    .saturating_add(self.epoch.elapsed().as_millis() as u64),
            );
        }
    }

    fn advance(&mut self, target: u64) {
        while let Some(job) = self.data.flow.as_mut().and_then(|f| f.next_due(target)) {
            // Failure consumes just this job. The history entry records why.
            let _ = self.event(job);
        }
    }

    fn event(&mut self, job: Job) -> Result<(), Failure> {
        let flow = self.data.flow.as_ref().ok_or(NOT_FOUND)?;
        let time_ms = flow.now;
        let definition = flow.definition.clone();
        let event = definition
            .events
            .get(&job.event)
            .ok_or(Failure(404, "event_not_found"))?;
        if self.sequence == u64::MAX {
            return Err(EXHAUSTED);
        }
        let result = workflow::apply(event, &job.key, &mut self.data);
        let (status, outcome) = match &result {
            Ok(_) => (200, "applied"),
            Err(Failure(status, reason)) => (*status, *reason),
        };
        let origin = job.origin.or(Some(self.sequence + 1));
        self.record(Entry {
            kind: "event",
            origin,
            warnings: Vec::new(),
            timestamp_ms: timestamp(),
            time_ms: Some(time_ms),
            method: "EVENT",
            route: None,
            rule: Some(&job.event),
            status,
            outcome,
        });
        let data = result?;
        if let Some(target) = &event.webhook {
            let notice = Notice {
                data,
                origin,
                generation: self.generation,
                instance_id: self.id,
                event: job.event,
                key: job.key,
                time_ms,
                target: target.clone(),
            };
            if let Some(sender) = &self.workers.sender {
                match sender.clone().try_reserve_owned() {
                    Ok(permit) if self.store.is_some() => self.reserved.push((permit, notice)),
                    Ok(permit) => {
                        permit.send(notice);
                    }
                    Err(_) => self.delivery_result(&notice, (503, "webhook_queue_full")),
                }
            }
        }
        Ok(())
    }

    fn delivery_result(&mut self, notice: &Notice, (status, outcome): (u16, &'static str)) {
        self.record(Entry {
            warnings: Vec::new(),
            timestamp_ms: timestamp(),
            kind: "webhook",
            origin: notice.origin,
            time_ms: Some(notice.time_ms),
            method: "WEBHOOK",
            route: None,
            rule: Some(&notice.event),
            status,
            outcome,
        });
    }

    fn record(&mut self, entry: Entry<'_>) {
        let Some(sequence) = self.sequence.checked_add(1) else {
            return;
        };
        self.sequence = sequence;
        if self.diagnostics.json() || (self.diagnostics.metrics && entry.outcome == "webhook_retry")
        {
            self.observations.push(Observation {
                kind: entry.kind,
                instance_id: self.id,
                generation: self.generation,
                sequence,
                origin_sequence: entry.origin,
                timestamp_ms: entry.timestamp_ms,
                status: entry.status,
                outcome: entry.outcome,
            });
        }
        if self.history.len() == self.retention.count {
            self.history.pop_front();
        }
        self.history.push_back(Interaction {
            warnings: entry.warnings,
            correlation_id: format!("{}-{sequence}", self.id),
            instance_id: self.id,
            generation: self.generation,
            sequence,
            timestamp_ms: entry.timestamp_ms,
            time_ms: entry.time_ms,
            method: entry.method.chars().take(32).collect(),
            route: entry.route.map(str::to_owned),
            rule: entry.rule.map(str::to_owned),
            status: entry.status,
            outcome: entry.outcome.into(),
        });
    }
}

impl Registry {
    pub fn metrics(&self) -> Result<String, Failure> {
        let handles = self.handles.lock().map_err(|_| UNAVAILABLE)?;
        let (mut active, mut pending, mut queued) = (0, 0, 0);
        for handle in handles.live.values() {
            let slot = handle.lock().map_err(|_| UNAVAILABLE)?;
            let Some(i) = slot.as_ref().filter(|i| !i.expired()) else {
                continue;
            };
            active += 1;
            if let Some(flow) = &i.data.flow {
                pending += flow.status().pending;
            }
            if let Some(sender) = &i.workers.sender {
                queued += sender.max_capacity() - sender.capacity();
            }
        }
        Ok(self.diagnostics.render(active, pending, queued))
    }

    pub fn persistent(&self) -> bool {
        self.store.is_some()
    }

    pub fn memory(retention: Retention) -> Self {
        Self {
            retention,
            ..Self::default()
        }
    }

    pub fn recover(
        default: &Scenario,
        store: Arc<Store>,
        retention: Retention,
        policy: Policy,
        state: crate::storage::Recovery,
    ) -> Result<(Self, crate::catalog::Catalog), String> {
        if state.instances.len() > MAX_INSTANCES {
            return Err("too many stored instances".into());
        }
        let catalog = crate::catalog::Catalog::recover(
            store.clone(),
            policy.clone(),
            state.last_revision,
            state.catalog,
        )?;
        let mut registry = Self {
            store: Some(store),
            ..Self::memory(retention)
        };
        let mut live = BTreeMap::new();
        for (id, bytes) in state.instances {
            let saved: StoredInstance =
                serde_json::from_slice(&bytes).map_err(|e| format!("instance {id}: {e}"))?;
            let pinned = if let Some((revision, document)) = saved.pinned {
                if revision == 0 || revision > state.last_revision {
                    return Err("invalid instance revision".into());
                }
                Some(Arc::new(Revision {
                    scenario: policy.compile(&document)?,
                    revision,
                    document,
                }))
            } else {
                None
            };
            let scenario = pinned.as_ref().map_or(default, |r| &r.scenario);
            let name = scenario.name.clone();
            let seed = scenario.initial.clone().unwrap_or_default();
            let data = seed.restore(saved.records, scenario.routes.len())?;
            let mut instance = Instance::new(id, &name, data, pinned, &registry);
            if saved.access.is_some() != policy.destinations.is_some() {
                return Err("invalid instance access".into());
            }
            instance.access = saved.access;
            instance.generation = saved.generation;
            instance.sequence = saved.sequence;
            instance.history = saved.history;
            let mut previous = 0;
            if id == 0 || id > state.last_id || instance.history.len() > 1024 {
                return Err("invalid stored instance".into());
            }
            for entry in &instance.history {
                if entry.instance_id != id
                    || entry.sequence <= previous
                    || entry.sequence > instance.sequence
                    || entry.generation > instance.generation
                    || entry.correlation_id != format!("{}-{}", id, entry.sequence)
                {
                    return Err("invalid stored history".into());
                }
                previous = entry.sequence;
            }
            live.insert(id, Arc::new(Mutex::new(Some(instance))));
        }
        registry.handles = Mutex::new(Handles {
            sequence: state.last_id,
            live,
        });
        Ok((registry, catalog))
    }

    pub fn resume(&self) -> Result<(), String> {
        let handles = self.handles.lock().map_err(|_| "registry unavailable")?;
        for handle in handles.live.values() {
            if let Some(i) = handle.lock().map_err(|_| "instance unavailable")?.as_mut() {
                i.diagnostics = self.diagnostics.clone();
                i.start(handle, self.destinations.clone());
                if i.data.broker.is_some() {
                    i.transaction(|_| ())
                        .map_err(|_| "message recovery failed")?;
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn create(&self, seed: &Records, scenario: &str) -> Result<Summary, Failure> {
        self.create_bound(seed, scenario, None, None)
    }

    pub fn launch(
        &self,
        revision: Arc<Revision>,
        principal: Option<(&Shared, &User)>,
    ) -> Result<Summary, Failure> {
        let empty = Records::default();
        self.create_bound(
            revision.scenario.initial.as_ref().unwrap_or(&empty),
            &revision.scenario.name,
            Some(revision.clone()),
            principal,
        )
    }

    pub fn create_bound(
        &self,
        seed: &Records,
        scenario: &str,
        pinned: Option<Arc<Revision>>,
        principal: Option<(&Shared, &User)>,
    ) -> Result<Summary, Failure> {
        let mut handles = self.handles.lock().map_err(|_| UNAVAILABLE)?;
        if handles.live.len() >= MAX_INSTANCES {
            return Err(Failure(409, "instance_limit"));
        }
        let id = handles.sequence.checked_add(1).ok_or(EXHAUSTED)?;
        let mut instance = Instance::new(id, scenario, seed.clone(), pinned, self);
        if seed.broker.as_ref().is_some_and(|b| b.durable()) && !self.persistent() {
            return Err(Failure(409, "database_required"));
        }
        if let Some((shared, user)) = principal {
            let mut count = 0;
            for h in handles.live.values() {
                let slot = h.lock().map_err(|_| UNAVAILABLE)?;
                if slot
                    .as_ref()
                    .and_then(|i| i.access.as_ref())
                    .is_some_and(|a| a.owner == user.name)
                {
                    count += 1;
                }
            }
            if count >= shared.limit {
                return Err(Failure(409, "user_instance_limit"));
            }
            instance.access = Some(shared.access(user));
        }
        instance.persist(true)?;
        handles.sequence = id;
        let handle = Arc::new(Mutex::new(None));
        let result = instance.summary();
        {
            let mut slot = handle.lock().map_err(|_| UNAVAILABLE)?;
            instance.start(&handle, self.destinations.clone());
            *slot = Some(instance);
        }
        handles.live.insert(id, handle);
        Ok(result)
    }

    fn handle(&self, id: u64) -> Result<Handle, Failure> {
        self.handles
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .live
            .get(&id)
            .cloned()
            .ok_or(NOT_FOUND)
    }

    fn with<T>(
        &self,
        id: u64,
        f: impl FnOnce(&mut Instance) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let handle = self.handle(id)?;
        let mut slot = handle.lock().map_err(|_| UNAVAILABLE)?;
        let i = slot.as_mut().filter(|i| !i.expired()).ok_or(NOT_FOUND)?;
        i.transaction(|i| {
            i.sync_clock();
            f(i)
        })?
    }

    pub fn expire(&self) -> Result<(), Failure> {
        let mut ids = Vec::new();
        {
            let handles = self.handles.lock().map_err(|_| UNAVAILABLE)?;
            for (&id, handle) in &handles.live {
                if handle
                    .lock()
                    .map_err(|_| UNAVAILABLE)?
                    .as_ref()
                    .is_some_and(Instance::expired)
                {
                    ids.push(id);
                }
            }
        }
        for id in ids {
            match self.delete(id) {
                Ok(()) | Err(Failure(404, _)) => (),
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub fn authorize(&self, id: u64, user: &User, write: bool) -> Result<(), Failure> {
        let handle = self.handle(id)?;
        let slot = handle.lock().map_err(|_| UNAVAILABLE)?;
        let access = slot
            .as_ref()
            .filter(|i| !i.expired())
            .and_then(|i| i.access.as_ref())
            .filter(|a| a.visible(user))
            .ok_or(NOT_FOUND)?;
        if write && (user.role == Role::Viewer || !access.owner(user)) {
            return Err(Failure(403, "forbidden"));
        }
        Ok(())
    }

    pub fn share(&self, id: u64, grant: Grant) -> Result<Summary, Failure> {
        let handle = self.handle(id)?;
        let mut slot = handle.lock().map_err(|_| UNAVAILABLE)?;
        let i = slot.as_mut().filter(|i| !i.expired()).ok_or(NOT_FOUND)?;
        let mut access = i.access.clone().ok_or(NOT_FOUND)?;
        access.readers = grant.readers;
        let old = i.access.replace(access);
        if let Err(error) = i.persist(false) {
            i.access = old;
            return Err(error);
        }
        Ok(i.summary())
    }

    pub fn redeliver(&self, id: u64) -> Result<(), Failure> {
        let handle = self.handle(id)?;
        let mut slot = handle.lock().map_err(|_| UNAVAILABLE)?;
        let i = slot.as_mut().filter(|i| !i.expired()).ok_or(NOT_FOUND)?;
        let notice = i
            .failed
            .as_ref()
            .ok_or(Failure(409, "no_failed_delivery"))?;
        let sender = i.workers.sender.as_ref().ok_or(UNAVAILABLE)?;
        sender
            .try_send(notice.clone())
            .map_err(|_| Failure(503, "webhook_queue_full"))?;
        i.failed = None;
        Ok(())
    }

    pub fn list(&self, user: Option<&User>) -> Result<Vec<Summary>, Failure> {
        let handles: Vec<_> = self
            .handles
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .live
            .values()
            .cloned()
            .collect();
        let mut result = Vec::new();
        for handle in handles {
            if let Some(instance) = handle.lock().map_err(|_| UNAVAILABLE)?.as_mut() {
                if instance.expired()
                    || user.is_some_and(|u| !instance.access.as_ref().is_some_and(|a| a.visible(u)))
                {
                    continue;
                }
                result.push(instance.transaction(|i| {
                    i.sync_clock();
                    i.summary()
                })?);
            }
        }
        Ok(result)
    }

    pub fn inspect(&self, id: u64) -> Result<Summary, Failure> {
        self.with(id, |i| Ok(i.summary()))
    }

    pub fn verify(&self, id: u64, body: &[u8]) -> Result<serde_json::Value, Failure> {
        let plan = verification::Plan::parse(body)?;
        let handle = self.handle(id)?;
        let mut slot = handle.lock().map_err(|_| UNAVAILABLE)?;
        // Checking history must not drive the real clock or consume a queued event.
        slot.as_mut()
            .filter(|i| !i.expired())
            .ok_or(NOT_FOUND)?
            .transaction(|i| plan.check(&i.history, i.sequence))?
    }

    pub fn history(&self, id: u64) -> Result<VecDeque<Interaction>, Failure> {
        self.with(id, |i| Ok(i.history.clone()))
    }

    pub fn snapshot(&self, id: u64) -> Result<Snapshot, Failure> {
        self.with(id, |i| {
            let mut manual_events = BTreeMap::new();
            if let Some(flow) = &i.data.flow {
                for (name, event) in &flow.definition.events {
                    if event.manual {
                        manual_events.insert(name.clone(), event.collection.clone());
                    }
                }
            }
            Ok(Snapshot {
                messages: i
                    .data
                    .broker
                    .as_ref()
                    .map(|b| b.view(i.generation, i.now())),
                summary: i.summary(),
                collections: i.data.snapshot(),
                manual_events,
                history: i.history.clone(),
            })
        })
    }

    pub fn clear(&self, id: u64) -> Result<(), Failure> {
        self.with(id, |i| {
            i.history.clear();
            Ok(())
        })
    }

    pub fn reset(&self, id: u64, seed: &Records) -> Result<Summary, Failure> {
        let handle = self.handle(id)?;
        let mut slot = handle.lock().map_err(|_| UNAVAILABLE)?;
        let i = slot.as_mut().filter(|i| !i.expired()).ok_or(NOT_FOUND)?;
        let generation = i.generation.checked_add(1).ok_or(EXHAUSTED)?;
        i.transaction(|i| {
            i.generation = generation;
            i.data = i.pinned.as_ref().map_or_else(
                || seed.clone(),
                |r| r.scenario.initial.clone().unwrap_or_default(),
            );
        })?;
        i.start(&handle, self.destinations.clone());
        Ok(i.summary())
    }

    pub fn delete(&self, id: u64) -> Result<(), Failure> {
        // Invalidate even handles already handed to a request still reading its body.
        let handle = self.handle(id)?;
        {
            let mut slot = handle.lock().map_err(|_| UNAVAILABLE)?;
            if slot.is_none() {
                return Err(NOT_FOUND);
            }
            if let Some(store) = &self.store {
                store.delete(id)?;
            }
            slot.take();
        }
        self.handles
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .live
            .remove(&id);
        Ok(())
    }

    pub fn ticket(&self, id: u64) -> Result<Ticket, Failure> {
        let handle = self.handle(id)?;
        let (generation, pinned) = {
            let slot = handle.lock().map_err(|_| UNAVAILABLE)?;
            let instance = slot.as_ref().filter(|i| !i.expired()).ok_or(NOT_FOUND)?;
            (instance.generation, instance.pinned.clone())
        };
        Ok(Ticket {
            handle,
            generation,
            pinned,
        })
    }
}

impl Ticket {
    fn access<T>(
        self,
        action: impl FnOnce(&mut Instance) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let mut slot = self.handle.lock().map_err(|_| UNAVAILABLE)?;
        let instance = slot.as_mut().filter(|i| !i.expired()).ok_or(NOT_FOUND)?;
        if instance.generation != self.generation {
            return Err(Failure(409, "instance_reset"));
        }
        instance.transaction(|instance| {
            instance.sync_clock();
            action(instance)
        })?
    }

    pub fn control(self, input: Control) -> Result<Summary, Failure> {
        self.access(|i| {
            let flow = i
                .data
                .flow
                .as_ref()
                .ok_or(Failure(404, "route_not_found"))?;
            match input {
                Control::Advance { advance_ms } => {
                    if flow.definition.clock != Clock::Virtual {
                        return Err(Failure(409, "real_clock"));
                    }
                    let target = flow
                        .now
                        .checked_add(advance_ms)
                        .ok_or(Failure(422, "clock_overflow"))?;
                    i.advance(target);
                }
                Control::Trigger { trigger, key } => {
                    if !crate::actions::valid_key(&key) {
                        return Err(Failure(422, "invalid_record_key"));
                    }
                    if !flow
                        .definition
                        .events
                        .get(&trigger)
                        .is_some_and(|e| e.manual)
                    {
                        return Err(Failure(404, "event_not_found"));
                    }
                    i.event(Job {
                        origin: None,
                        event: trigger,
                        key,
                    })?;
                }
            }
            Ok(i.summary())
        })
    }

    pub fn commit<'a>(
        self,
        timestamp_ms: u64,
        method: &str,
        route: Option<&str>,
        mut warnings: Vec<Warning>,
        execute: impl FnOnce(
            &mut Records,
            &mut Vec<Warning>,
        ) -> (Option<&'a str>, Result<Reply, Failure>),
    ) -> Result<Reply, Failure> {
        self.access(|i| {
            if i.sequence == u64::MAX {
                return Err(EXHAUSTED);
            }
            let origin = i.sequence + 1;
            let order = i.data.flow.as_ref().map_or(0, |f| f.last_order());
            let (rule, result) = execute(&mut i.data, &mut warnings);
            if let Some(flow) = &mut i.data.flow {
                flow.link_schedules(order, origin);
            }
            let (status, outcome) = match &result {
                Ok(reply) => (
                    reply.status,
                    match reply.fault {
                        Some(crate::engine::Fault::Disconnect) => "disconnect",
                        Some(crate::engine::Fault::MalformedJson) => "malformed_json",
                        None if reply.delay_ms > 0 => "delayed",
                        None if rule.is_some() => "respond",
                        None => "fallback",
                    },
                ),
                Err(Failure(status, code)) => (*status, *code),
            };
            i.record(Entry {
                origin: Some(origin),
                kind: "simulation",
                warnings,
                timestamp_ms,
                time_ms: i.data.flow.as_ref().map(|f| f.now),
                method,
                route,
                rule,
                status,
                outcome,
            });
            if i.workers.timer.is_some() {
                i.workers.wake.notify_one();
            }
            result
        })
    }
}

impl Instance {
    fn now(&self) -> u64 {
        self.data.flow.as_ref().map_or(0, |f| f.now)
    }
    fn message_record(&mut self, operation: &'static str, queue: &str, error: Option<&Failure>) {
        self.record(Entry {
            origin: None,
            kind: "message",
            warnings: vec![],
            timestamp_ms: timestamp(),
            time_ms: Some(self.now()),
            method: "AMQP",
            route: None,
            rule: Some(queue),
            status: error.map_or(200, |e| e.0),
            outcome: error.map_or(operation, |e| e.1),
        });
    }

    fn process_inputs(&mut self) {
        // No handler can publish synchronously. Each iteration consumes one of at most 256 inputs.
        for _ in 0..256 {
            if self.sequence == u64::MAX {
                break;
            }
            let Some(b) = &self.data.broker else { break };
            let Some(item) = b.pending(self.now()) else {
                break;
            };
            let handlers = b.handlers.clone();
            let item = item.clone();
            let origin = self.sequence + 1;
            let order = self.data.flow.as_ref().map_or(0, |f| f.last_order());
            let result = serde_json::from_slice::<serde_json::Value>(&item.payload.body)
                .map_err(|_| Failure(422, "invalid_message_json"))
                .and_then(|body| {
                    handlers[&item.queue].run(
                        Some(&mut self.data),
                        &Default::default(),
                        Some(&body),
                        Some(&serde_json::Value::String(
                            item.payload.correlation_id.clone(),
                        )),
                        &mut Default::default(),
                    )
                });
            if let Some(flow) = &mut self.data.flow {
                flow.link_schedules(order, origin);
            }
            if let Some(b) = &mut self.data.broker {
                b.consumed(item.id, result.as_ref().err().map(|e| e.1));
            }
            self.message_record("handled", &item.queue, result.as_ref().err());
        }
        self.workers.wake.notify_one();
    }
}

impl Ticket {
    pub fn messaging<T>(
        &self,
        session: Option<u64>,
        operation: &'static str,
        queue: &str,
        change: impl FnOnce(&mut crate::messaging::Broker, u64, bool) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.messaging_result(session, |_| operation, queue, change)
    }

    pub fn messaging_result<T>(
        &self,
        session: Option<u64>,
        operation: impl FnOnce(&T) -> &'static str,
        queue: &str,
        change: impl FnOnce(&mut crate::messaging::Broker, u64, bool) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.clone().access(|i| {
            if i.sequence == u64::MAX {
                return Err(EXHAUSTED);
            }
            let now = i.now();
            let broker = i
                .data
                .broker
                .as_mut()
                .ok_or(Failure(404, "messaging_disabled"))?;
            if session.is_some_and(|s| !broker.active(s)) {
                return Err(Failure(409, "session_closed"));
            }
            let result = change(broker, now, i.store.is_some());
            match &result {
                Ok(value) => i.message_record(operation(value), queue, None),
                Err(error) => i.message_record(error.1, queue, Some(error)),
            }
            result
        })
    }

    pub fn live(&self, session: u64, check_ready: bool) -> Result<bool, Failure> {
        let slot = self.handle.lock().map_err(|_| UNAVAILABLE)?;
        let i = slot
            .as_ref()
            .filter(|i| !i.expired() && i.generation == self.generation)
            .ok_or(NOT_FOUND)?;
        let b = i
            .data
            .broker
            .as_ref()
            .filter(|b| b.active(session))
            .ok_or(NOT_FOUND)?;
        let now = if i
            .data
            .flow
            .as_ref()
            .is_some_and(|f| f.definition.clock == Clock::Real)
        {
            i.offset
                .saturating_add(i.epoch.elapsed().as_millis() as u64)
        } else {
            i.now()
        };
        Ok(!check_ready || b.ready(session, now).is_some())
    }
}
impl Registry {
    pub fn messages(
        &self,
        id: u64,
        input: Option<crate::messaging::Control>,
    ) -> Result<serde_json::Value, Failure> {
        self.with(id, |i| {
            let now = i.now();
            if let Some(control) = input {
                if i.generation != control.generation {
                    return Err(Failure(409, "instance_reset"));
                }
                if i.sequence == u64::MAX {
                    return Err(EXHAUSTED);
                }
                let broker = i
                    .data
                    .broker
                    .as_mut()
                    .ok_or(Failure(404, "messaging_disabled"))?;
                let op = control.command.label();
                broker.control(control.command, now, i.store.is_some())?;
                i.message_record(op, "control", None);
            }
            Ok(i.data
                .broker
                .as_ref()
                .ok_or(Failure(404, "messaging_disabled"))?
                .view(i.generation, now))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn obsolete_tickets_cannot_execute_or_append() {
        let registry = Registry::default();
        let seed = Records::default();
        let id = registry.create(&seed, "test").unwrap().id;
        let old = registry.ticket(id).unwrap();
        registry.reset(id, &seed).unwrap();
        assert_eq!(
            old.commit(0, "POST", None, vec![], |_, _| panic!("stale write"))
                .unwrap_err(),
            Failure(409, "instance_reset")
        );
        assert!(registry.history(id).unwrap().is_empty());
        let old = registry.ticket(id).unwrap();
        registry.delete(id).unwrap();
        assert_ne!(registry.create(&seed, "test").unwrap().id, id);
        assert_eq!(
            old.commit(1, "POST", None, vec![], |_, _| panic!("deleted write"))
                .unwrap_err(),
            NOT_FOUND
        );
    }

    #[test]
    fn limits_and_oldest_first_eviction() {
        let registry = Registry::default();
        let seed = Records::default();
        for _ in 0..MAX_INSTANCES {
            registry.create(&seed, "test").unwrap();
        }
        assert!(matches!(
            registry.create(&seed, "test"),
            Err(Failure(409, "instance_limit"))
        ));
        for n in 0..=MAX_HISTORY {
            let _ = registry
                .ticket(1)
                .unwrap()
                .commit(n as u64, "GET", None, vec![], |_, _| {
                    (None, Err(Failure(404, "route_not_found")))
                });
        }
        let history = registry.history(1).unwrap();
        assert_eq!(history.len(), MAX_HISTORY);
        assert_eq!(history[0].sequence, 2);
        assert_eq!(history[0].timestamp_ms, 1);
        assert_eq!(history.back().unwrap().sequence, MAX_HISTORY as u64 + 1);
        assert!(registry.history(2).unwrap().is_empty());
    }

    #[test]
    fn failing_event_does_not_block_the_next_or_cross_reset() {
        let seed = crate::load(include_str!("../examples/reporting-workflow.yaml"))
            .unwrap()
            .initial
            .unwrap();
        let registry = Registry::default();
        registry.create(&seed, "test").unwrap();
        let handle = Arc::downgrade(&registry.handle(1).unwrap());
        let schedule = |i: &mut Instance| {
            i.data
                .store(
                    "reports",
                    "x".into(),
                    br#"{"validation":"PENDING"}"#.to_vec(),
                )
                .unwrap();
            let flow = i.data.flow.as_mut().unwrap();
            for (event, key) in [
                ("accept", "x"),
                ("technical", "absent"),
                ("technical", "x"),
                ("accept", "x"),
            ] {
                flow.schedule(event, key.into(), 10).unwrap();
            }
        };
        current(&handle, 0, schedule).unwrap();
        registry.reset(1, &seed).unwrap();
        assert_eq!(current(&handle, 0, |i| i.advance(10)), None);
        current(&handle, 1, |i| {
            i.advance(10);
            assert!(i.history.is_empty());
            schedule(i);
            i.advance(20);
            let outcomes: Vec<_> = i.history.iter().map(|h| h.outcome.as_str()).collect();
            assert_eq!(
                outcomes,
                ["condition_failed", "record_not_found", "applied", "applied"]
            );
            assert_eq!(
                i.data.read("reports", "x").unwrap()["validation"],
                "ACCEPTED"
            );
            schedule(i);
        })
        .unwrap();
        let ticket = registry.ticket(1).unwrap();
        registry.delete(1).unwrap();
        assert_eq!(current(&handle, 1, |i| i.advance(30)), None);
        assert!(matches!(
            ticket.control(Control::Advance { advance_ms: 10 }),
            Err(NOT_FOUND)
        ));
    }

    #[tokio::test]
    async fn restored_real_timer_runs_from_checkpoint_without_polling() {
        let config = include_str!("../examples/reporting-workflow.yaml")
            .replace("clock: virtual", "clock: real");
        let scenario = crate::load(&config).unwrap();
        let mut seed = scenario.initial.clone().unwrap();
        seed.store("reports", "x".into(), b"{}".to_vec()).unwrap();
        let flow = seed.flow.as_mut().unwrap();
        flow.now = 5000;
        flow.schedule("technical", "x".into(), 10).unwrap();
        let path = std::env::temp_dir().join(format!(
            "bis-clock-{}-{}.sqlite",
            std::process::id(),
            timestamp()
        ));
        let open = || {
            let (store, state) = Store::open(&path, &config, 2).unwrap();
            Registry::recover(
                &scenario,
                Arc::new(store),
                Retention::default(),
                Policy::default(),
                state,
            )
            .unwrap()
            .0
        };
        let registry = open();
        registry.create(&seed, "test").unwrap();
        drop(registry);
        let registry = open();
        let handle = registry.handle(1).unwrap();
        assert_eq!(
            handle
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .data
                .flow
                .as_ref()
                .unwrap()
                .now,
            5000
        );
        registry.resume().unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(entry) = handle.lock().unwrap().as_ref().unwrap().history.front() {
                    assert_eq!(entry.time_ms, Some(5010));
                    assert_eq!(entry.outcome, "applied");
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        drop((registry, handle));
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn storage_failure_discards_all_receipts_and_restores_the_job() {
        let text = include_str!("../examples/reporting-messaging.yaml")
            .replace("audit: {}", "audit: { durable: true }");
        let scenario = crate::load(&text).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (store, state) = Store::open(&dir.path().join("test.sqlite"), &text, 8).unwrap();
        let store = Arc::new(store);
        let (registry, _) = Registry::recover(
            &scenario,
            store.clone(),
            Retention::default(),
            Policy {
                database: true,
                ..Default::default()
            },
            state,
        )
        .unwrap();
        let id = registry
            .create(scenario.initial.as_ref().unwrap(), "test")
            .unwrap()
            .id;
        registry
            .with(id, |i| {
                i.data
                    .store("reports", "x".into(), br#"{"correlation":"x"}"#.to_vec())?;
                i.data
                    .flow
                    .as_mut()
                    .unwrap()
                    .schedule("technical", "x".into(), 1)?;
                i.message_record("setup", "test", None);
                Ok(())
            })
            .unwrap();
        store.read_only(true);
        assert!(matches!(
            registry
                .ticket(id)
                .unwrap()
                .control(Control::Advance { advance_ms: 1 }),
            Err(crate::storage::FAILED)
        ));
        store.read_only(false);
        assert_eq!(
            registry.messages(id, None).unwrap()["copies"],
            serde_json::json!([])
        );
        assert_eq!(registry.inspect(id).unwrap().workflow.unwrap().pending, 1);
        registry
            .ticket(id)
            .unwrap()
            .control(Control::Advance { advance_ms: 1 })
            .unwrap();
        assert_eq!(
            registry.messages(id, None).unwrap()["copies"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[tokio::test]
    async fn failed_commit_restores_jobs_history_and_webhook_capacity() {
        let config = include_str!("../examples/reporting-workflow.yaml").replace(
            "set: { technical: ACCEPTED }",
            "set: { technical: ACCEPTED }\n      webhook: http://127.0.0.1:8123/test",
        );
        let scenario = crate::load(&config).unwrap();
        let seed = scenario.initial.as_ref().unwrap();
        let path = std::env::temp_dir().join(format!(
            "bis-rollback-{}-{}.sqlite",
            std::process::id(),
            timestamp()
        ));
        let (store, state) = Store::open(&path, &config, 2).unwrap();
        let store = Arc::new(store);
        let (registry, catalog) = Registry::recover(
            &scenario,
            store.clone(),
            Retention::default(),
            Policy::default(),
            state,
        )
        .unwrap();
        store.read_only(true);
        assert!(matches!(
            registry.create(seed, "test"),
            Err(crate::storage::FAILED)
        ));
        assert!(matches!(
            catalog.save(crate::load(&config).unwrap(), config.clone(), 0),
            Err(crate::storage::FAILED)
        ));
        assert!(catalog.list().unwrap().is_empty());
        store.read_only(false);
        assert_eq!(registry.create(seed, "test").unwrap().id, 1);
        let handle = Arc::downgrade(&registry.handle(1).unwrap());
        let (sender, mut receiver) = mpsc::channel(1);
        current(&handle, 0, |i| {
            i.workers.sender = Some(sender);
            i.data.store("reports", "x".into(), b"{}".to_vec()).unwrap();
            i.data
                .flow
                .as_mut()
                .unwrap()
                .schedule("technical", "x".into(), 1)
                .unwrap();
        })
        .unwrap();
        store.read_only(true);
        assert!(matches!(
            registry
                .ticket(1)
                .unwrap()
                .control(Control::Advance { advance_ms: 1 }),
            Err(crate::storage::FAILED)
        ));
        assert!(receiver.try_recv().is_err());
        assert!(matches!(
            registry.reset(1, seed),
            Err(crate::storage::FAILED)
        ));
        assert!(matches!(registry.delete(1), Err(crate::storage::FAILED)));
        let snapshot = registry.snapshot(1).unwrap();
        assert_eq!(snapshot.summary.generation, 0);
        assert!(snapshot.history.is_empty());
        current(&handle, 0, |i| {
            assert_eq!(i.data.flow.as_ref().unwrap().deadline(), Some(1));
            assert_eq!(i.data.read("reports", "x").unwrap(), serde_json::json!({}));
        })
        .unwrap();
        store.read_only(false);
        registry
            .ticket(1)
            .unwrap()
            .control(Control::Advance { advance_ms: 1 })
            .unwrap();
        assert_eq!(receiver.try_recv().unwrap().key, "x");
        assert_eq!(registry.history(1).unwrap()[0].sequence, 1);
        drop((registry, catalog, store));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn retention_expires_at_the_exact_boundary() {
        let registry = Registry::memory(Retention {
            count: 2,
            ttl_ms: Some(1000),
        });
        registry.create(&Records::default(), "test").unwrap();
        let now = timestamp();
        registry
            .ticket(1)
            .unwrap()
            .commit(now, "GET", None, vec![], |_, _| (None, Err(NOT_FOUND)))
            .err()
            .unwrap();
        let handle = registry.handle(1).unwrap();
        let mut slot = handle.lock().unwrap();
        let i = slot.as_mut().unwrap();
        i.prune(now + 999);
        assert_eq!(i.history.len(), 1);
        i.prune(now + 1000);
        assert!(i.history.is_empty());
        assert_eq!(i.sequence, 1);
    }

    #[tokio::test]
    async fn webhook_pressure_and_stale_completion_are_isolated() {
        // No yield until reset. The first 64 notifications fill the bounded channel.
        let config = include_str!("../examples/reporting-workflow.yaml").replace(
            "set: { technical: ACCEPTED }",
            "set: { technical: ACCEPTED }\n      webhook: http://127.0.0.1:8123/test",
        );
        let seed = crate::load(&config).unwrap().initial.unwrap();
        let registry = Registry::default();
        registry.create(&seed, "test").unwrap();
        let handle = Arc::downgrade(&registry.handle(1).unwrap());
        current(&handle, 0, |i| {
            i.data.store("reports", "x".into(), b"{}".to_vec()).unwrap();
            let flow = i.data.flow.as_mut().unwrap();
            for _ in 0..65 {
                flow.schedule("technical", "x".into(), 1).unwrap();
            }
            i.advance(1);
            assert_eq!(i.history.back().unwrap().outcome, "webhook_queue_full");
            assert_eq!(
                i.data.read("reports", "x").unwrap()["technical"],
                "ACCEPTED"
            );
        })
        .unwrap();
        registry.reset(1, &seed).unwrap();
        assert_eq!(current(&handle, 0, |_| panic!("stale result")), None::<()>);
        tokio::task::yield_now().await;
        assert_eq!(registry.history(1).unwrap().len(), 66);
    }
}
