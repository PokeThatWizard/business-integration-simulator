use crate::{
    actions::{Failure, Records},
    engine::Reply,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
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
    scenario: String,
    id: u64,
    generation: u64,
    data: Records,
    sequence: u64,
    history: VecDeque<Interaction>,
}

#[derive(Serialize)]
pub(crate) struct Summary {
    scenario: String,
    id: u64,
    base_path: String,
    generation: u64,
    records: usize,
    interactions: u64,
}

impl Instance {
    fn summary(&self) -> Summary {
        Summary {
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

impl Registry {
    pub fn create(&self, seed: &Records, scenario: &str) -> Result<Summary, Failure> {
        let data = seed.clone();
        let mut handles = self.handles.lock().map_err(|_| UNAVAILABLE)?;
        if handles.live.len() >= MAX_INSTANCES {
            return Err(Failure(409, "instance_limit"));
        }
        let id = handles.sequence.checked_add(1).ok_or(EXHAUSTED)?;
        handles.sequence = id;
        let instance = Instance {
            scenario: scenario.into(),
            id,
            generation: 0,
            data,
            sequence: 0,
            history: VecDeque::new(),
        };
        let result = instance.summary();
        handles
            .live
            .insert(id, Arc::new(Mutex::new(Some(instance))));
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
        f(slot.as_mut().ok_or(NOT_FOUND)?)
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
            if let Some(instance) = handle.lock().map_err(|_| UNAVAILABLE)?.as_ref() {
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

    pub fn reset(&self, id: u64, seed: &Records) -> Result<Summary, Failure> {
        self.with(id, |i| {
            i.generation = i.generation.checked_add(1).ok_or(EXHAUSTED)?;
            i.data = seed.clone();
            Ok(i.summary())
        })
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
    // All synchronous work for this request and the corresponding evidence share one lock.
    pub fn commit(
        self,
        timestamp_ms: u64,
        method: &str,
        route: Option<&str>,
        rule: Option<&str>,
        execute: impl FnOnce(&mut Records) -> Result<Reply, Failure>,
    ) -> Result<Reply, Failure> {
        let mut slot = self.handle.lock().map_err(|_| UNAVAILABLE)?;
        let i = slot.as_mut().ok_or(NOT_FOUND)?;
        if self.generation != i.generation {
            return Err(Failure(409, "instance_reset"));
        }
        let sequence = i.sequence.checked_add(1).ok_or(EXHAUSTED)?;
        let result = execute(&mut i.data);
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
        i.sequence = sequence;
        if i.history.len() == MAX_HISTORY {
            i.history.pop_front();
        }
        i.history.push_back(Interaction {
            correlation_id: format!("{}-{sequence}", i.id),
            instance_id: i.id,
            generation: i.generation,
            sequence,
            timestamp_ms,
            method: method.chars().take(32).collect(),
            route: route.map(str::to_owned),
            rule: rule.map(str::to_owned),
            status,
            outcome,
        });
        result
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
            old.commit(0, "POST", None, None, |_| panic!("stale write"))
                .unwrap_err(),
            Failure(409, "instance_reset")
        );
        assert!(registry.history(id).unwrap().is_empty());
        let old = registry.ticket(id).unwrap();
        registry.delete(id).unwrap();
        assert_ne!(registry.create(&seed, "test").unwrap().id, id);
        assert_eq!(
            old.commit(1, "POST", None, None, |_| panic!("deleted write"))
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
                .commit(n as u64, "GET", None, None, |_| {
                    Err(Failure(404, "route_not_found"))
                });
        }
        let history = registry.history(1).unwrap();
        assert_eq!(history.len(), MAX_HISTORY);
        assert_eq!(history[0].sequence, 2);
        assert_eq!(history[0].timestamp_ms, 1);
        assert_eq!(history.back().unwrap().sequence, MAX_HISTORY as u64 + 1);
        assert!(registry.history(2).unwrap().is_empty());
    }
}
