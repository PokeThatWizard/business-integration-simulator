use crate::{
    actions::{Collections, Failure, Records},
    engine::Reply,
    schema::Warning,
    webhook::{self, Notice},
    workflow::{self, Clock, Control, Job},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{Notify, mpsc},
    task::AbortHandle,
};

const MAX_INSTANCES: usize = 32;
const MAX_HISTORY: usize = 256;
const NOT_FOUND: Failure = Failure(404, "instance_not_found");
const UNAVAILABLE: Failure = Failure(500, "instance_unavailable");
const EXHAUSTED: Failure = Failure(507, "sequence_exhausted");

type Handle = Arc<Mutex<Option<Instance>>>;

#[derive(Default)]
pub(crate) struct Registry {
    handles: Mutex<Handles>,
}

#[derive(Default)]
struct Handles {
    sequence: u64,
    live: BTreeMap<u64, Handle>,
}

struct Instance {
    epoch: Instant,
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
    summary: Summary,
    collections: Collections,
    manual_events: BTreeMap<String, String>,
    history: VecDeque<Interaction>,
}

impl Instance {
    fn summary(&self) -> Summary {
        Summary {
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

#[derive(Clone, Serialize)]
pub(crate) struct Interaction {
    #[serde(skip_serializing_if = "Vec::is_empty")]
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
    outcome: &'static str,
}

pub(crate) struct Ticket {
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
    let handle = handle.upgrade()?;
    let mut slot = handle.lock().ok()?;
    let instance = slot.as_mut().filter(|i| i.generation == generation)?;
    Some(action(instance))
}

async fn timer(handle: WeakHandle, generation: u64, wake: Arc<Notify>) {
    loop {
        let Some(delay) = current(&handle, generation, |i| {
            i.sync_clock();
            let flow = i.data.flow.as_ref()?;
            Some(flow.deadline()?.saturating_sub(flow.now))
        }) else {
            return;
        };
        match delay {
            None => wake.notified().await,
            Some(ms) => tokio::select! {
                _=wake.notified()=>{},
                _=tokio::time::sleep(Duration::from_millis(ms.min(86_400_000)))=>{},
            },
        }
    }
}

async fn deliveries(handle: WeakHandle, mut receiver: mpsc::Receiver<Notice>) {
    while let Some(notice) = receiver.recv().await {
        if current(&handle, notice.generation, |_| ()).is_none() {
            break;
        }
        let result = webhook::deliver(&notice).await;
        current(&handle, notice.generation, |i| {
            i.delivery_result(&notice, result)
        });
    }
}

pub(crate) fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

struct Entry<'a> {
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
    fn start(&mut self, handle: &Handle) {
        self.workers = Workers::default();
        self.epoch = Instant::now();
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
            workers.delivery =
                Some(tokio::spawn(deliveries(Arc::downgrade(handle), receiver)).abort_handle());
        }
    }

    fn sync_clock(&mut self) {
        if self
            .data
            .flow
            .as_ref()
            .is_some_and(|f| f.definition.clock == Clock::Real)
        {
            self.advance(self.epoch.elapsed().as_millis() as u64);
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
            Ok(()) => (200, "applied"),
            Err(Failure(status, reason)) => (*status, *reason),
        };
        self.record(Entry {
            warnings: Vec::new(),
            timestamp_ms: timestamp(),
            time_ms: Some(time_ms),
            method: "EVENT",
            route: None,
            rule: Some(&job.event),
            status,
            outcome,
        });
        result?;
        if let Some(target) = &event.webhook {
            let notice = Notice {
                generation: self.generation,
                instance_id: self.id,
                event: job.event,
                key: job.key,
                time_ms,
                target: target.clone(),
            };
            if let Some(sender) = &self.workers.sender
                && let Err(error) = sender.try_send(notice)
            {
                self.delivery_result(&error.into_inner(), (503, "webhook_queue_full"));
            }
        }
        Ok(())
    }

    fn delivery_result(&mut self, notice: &Notice, (status, outcome): (u16, &'static str)) {
        self.record(Entry {
            warnings: Vec::new(),
            timestamp_ms: timestamp(),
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
        if self.history.len() == MAX_HISTORY {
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
            outcome: entry.outcome,
        });
    }
}

impl Registry {
    pub fn create(&self, seed: &Records, scenario: &str) -> Result<Summary, Failure> {
        let data = seed.clone();
        let mut handles = self.handles.lock().map_err(|_| UNAVAILABLE)?;
        if handles.live.len() >= MAX_INSTANCES {
            return Err(Failure(409, "instance_limit"));
        }
        let id = handles.sequence.checked_add(1).ok_or(EXHAUSTED)?;
        handles.sequence = id;
        let mut instance = Instance {
            workers: Workers::default(),
            epoch: Instant::now(),
            scenario: scenario.into(),
            id,
            generation: 0,
            data,
            sequence: 0,
            history: VecDeque::new(),
        };
        let handle = Arc::new(Mutex::new(None));
        let result = instance.summary();
        {
            let mut slot = handle.lock().map_err(|_| UNAVAILABLE)?;
            instance.start(&handle);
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
        let i = slot.as_mut().ok_or(NOT_FOUND)?;
        i.sync_clock();
        f(i)
    }

    pub fn list(&self) -> Result<Vec<Summary>, Failure> {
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
                instance.sync_clock();
                result.push(instance.summary());
            }
        }
        Ok(result)
    }

    pub fn inspect(&self, id: u64) -> Result<Summary, Failure> {
        self.with(id, |i| Ok(i.summary()))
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
                summary: i.summary(),
                collections: i.data.snapshot(),
                manual_events,
                history: i.history.clone(),
            })
        })
    }

    pub fn reset(&self, id: u64, seed: &Records) -> Result<Summary, Failure> {
        let handle = self.handle(id)?;
        let mut slot = handle.lock().map_err(|_| UNAVAILABLE)?;
        let i = slot.as_mut().ok_or(NOT_FOUND)?;
        i.generation = i.generation.checked_add(1).ok_or(EXHAUSTED)?;
        i.data = seed.clone();
        i.start(&handle);
        Ok(i.summary())
    }

    pub fn delete(&self, id: u64) -> Result<(), Failure> {
        // Invalidate even handles already handed to a request still reading its body.
        let handle = self.handle(id)?;
        handle
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .take()
            .ok_or(NOT_FOUND)?;
        self.handles
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .live
            .remove(&id);
        Ok(())
    }

    pub fn ticket(&self, id: u64) -> Result<Ticket, Failure> {
        let handle = self.handle(id)?;
        let generation = handle
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .as_ref()
            .ok_or(NOT_FOUND)?
            .generation;
        Ok(Ticket { handle, generation })
    }
}

impl Ticket {
    fn access<T>(
        self,
        action: impl FnOnce(&mut Instance) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let mut slot = self.handle.lock().map_err(|_| UNAVAILABLE)?;
        let instance = slot.as_mut().ok_or(NOT_FOUND)?;
        if instance.generation != self.generation {
            return Err(Failure(409, "instance_reset"));
        }
        instance.sync_clock();
        action(instance)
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
        warnings: Vec<Warning>,
        execute: impl FnOnce(&mut Records) -> (Option<&'a str>, Result<Reply, Failure>),
    ) -> Result<Reply, Failure> {
        self.access(|i| {
            if i.sequence == u64::MAX {
                return Err(EXHAUSTED);
            }
            let (rule, result) = execute(&mut i.data);
            let (status, outcome) = match &result {
                Ok(reply) => (
                    reply.status,
                    if rule.is_some() {
                        "respond"
                    } else {
                        "fallback"
                    },
                ),
                Err(Failure(status, code)) => (*status, *code),
            };
            i.record(Entry {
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
            old.commit(0, "POST", None, vec![], |_| panic!("stale write"))
                .unwrap_err(),
            Failure(409, "instance_reset")
        );
        assert!(registry.history(id).unwrap().is_empty());
        let old = registry.ticket(id).unwrap();
        registry.delete(id).unwrap();
        assert_ne!(registry.create(&seed, "test").unwrap().id, id);
        assert_eq!(
            old.commit(1, "POST", None, vec![], |_| panic!("deleted write"))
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
                .commit(n as u64, "GET", None, vec![], |_| {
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
            let outcomes: Vec<_> = i.history.iter().map(|h| h.outcome).collect();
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
