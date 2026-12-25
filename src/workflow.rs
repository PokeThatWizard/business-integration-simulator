//! Synchronous workflow decisions. Elapsed time is supplied by the caller.
use crate::{
    actions::{Failure, Records, valid_key},
    config::{check_name, present},
    webhook::Target,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, sync::Arc};

const MAX_PENDING: usize = 256;
const LIMIT: Failure = Failure(507, "sequence_exhausted");

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Clock {
    Virtual,
    Real,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Definition {
    pub clock: Clock,
    pub events: BTreeMap<String, Event>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Event {
    pub collection: String,
    pub set: Map<String, Value>,
    #[serde(default)]
    pub when: Map<String, Value>,
    #[serde(default)]
    pub manual: bool,
    #[serde(default, deserialize_with = "present")]
    pub webhook: Option<Target>,
    #[serde(default, deserialize_with = "present")]
    pub webhook_data: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    pub publish: Option<crate::messaging::Publication>,
}

#[derive(Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecordMatch {
    pub collection: String,
    pub key: String,
    pub field: String,
    pub equals: Value,
}

impl RecordMatch {
    pub fn validate(&self, seed: &Records, capture: &[&str]) -> Result<(), String> {
        if !seed.has_collection(&self.collection)
            || self.field.is_empty()
            || !(valid_key(&self.key)
                || crate::actions::path_name(&self.key).is_some_and(|k| capture.contains(&k)))
        {
            return Err("invalid when.record collection, key or field".into());
        }
        Ok(())
    }

    pub fn matches(&self, records: &Records, path: &crate::engine::Fields) -> bool {
        let key = if let Some(name) = crate::actions::path_name(&self.key) {
            let Some(id) = path.get(name) else {
                return false;
            };
            id
        } else {
            &self.key
        };
        records
            .read(&self.collection, key)
            .is_ok_and(|value| value.get(&self.field) == Some(&self.equals))
    }
}

#[derive(Clone)]
pub(crate) struct Flow {
    pub definition: Arc<Definition>,
    pub now: u64,
    sequence: u64,
    queue: BTreeMap<(u64, u64), Job>,
    counts: BTreeMap<usize, u64>,
}

#[derive(Serialize)]
pub(crate) struct Status {
    clock: Clock,
    now_ms: u64,
    pub pending: usize,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Checkpoint {
    now: u64,
    sequence: u64,
    queue: Vec<((u64, u64), Job)>,
    counts: BTreeMap<usize, u64>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Job {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<u64>,
    pub event: String,
    pub key: String,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Control {
    Advance { advance_ms: u64 },
    Trigger { trigger: String, key: String },
}

impl Flow {
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            now: self.now,
            sequence: self.sequence,
            counts: self.counts.clone(),
            queue: self
                .queue
                .iter()
                .map(|(key, job)| (*key, job.clone()))
                .collect(),
        }
    }

    pub fn restore(&mut self, saved: Checkpoint, routes: usize) -> Result<(), String> {
        if saved.queue.len() > MAX_PENDING || saved.counts.keys().any(|index| *index >= routes) {
            return Err("invalid saved workflow bounds".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for ((due, order), job) in saved.queue {
            if due <= saved.now
                || order == 0
                || order > saved.sequence
                || !ids.insert(order)
                || !valid_key(&job.key)
                || !self.definition.events.contains_key(&job.event)
            {
                return Err("invalid pending event".into());
            }
            self.queue.insert((due, order), job);
        }
        self.now = saved.now;
        self.sequence = saved.sequence;
        self.counts = saved.counts;
        Ok(())
    }

    pub fn new(definition: Definition, seed: &Records) -> Result<Self, String> {
        if !(1..=128).contains(&definition.events.len()) {
            return Err("workflow.events requires 1–128 entries".into());
        }
        for (name, event) in &definition.events {
            check_name(name)?;
            if !seed.has_collection(&event.collection) {
                return Err(format!("workflow.events.{name}: unknown collection"));
            }
            if seed.expressions {
                if event.set.contains_key("$expr") {
                    return Err("set requires named record fields".into());
                }
                for value in event.set.values() {
                    crate::messaging::event_template(value, seed)?
                }
            }
            if let Some(payload) = &event.webhook_data {
                if !seed.expressions || !matches!(event.webhook, Some(Target::Local { .. })) {
                    return Err("webhook_data requires a schema 5 loopback webhook".into());
                }
                crate::messaging::event_template(payload, seed)?;
            }
            if event.set.is_empty() || event.set.contains_key("") || event.when.contains_key("") {
                return Err(format!(
                    "workflow.events.{name}: require a nonempty set and named fields"
                ));
            }
        }
        Ok(Self {
            definition: Arc::new(definition),
            now: 0,
            sequence: 0,
            queue: BTreeMap::new(),
            counts: BTreeMap::new(),
        })
    }

    pub fn status(&self) -> Status {
        Status {
            clock: self.definition.clock,
            now_ms: self.now,
            pending: self.queue.len(),
        }
    }

    pub fn count(&mut self, route: usize) -> Result<u64, Failure> {
        let n = self.counts.entry(route).or_default();
        *n = n.checked_add(1).ok_or(LIMIT)?;
        Ok(*n)
    }

    pub fn schedule(&mut self, event: &str, key: String, delay: u64) -> Result<(), Failure> {
        if self.queue.len() >= MAX_PENDING {
            return Err(Failure(507, "event_limit"));
        }
        let due = self
            .now
            .checked_add(delay)
            .ok_or(Failure(422, "clock_overflow"))?;
        self.sequence = self.sequence.checked_add(1).ok_or(LIMIT)?;
        self.queue.insert(
            (due, self.sequence),
            Job {
                origin: None,
                event: event.into(),
                key,
            },
        );
        Ok(())
    }

    pub fn last_order(&self) -> u64 {
        self.sequence
    }

    pub fn link_schedules(&mut self, after: u64, origin: u64) {
        if self.sequence > after {
            for ((_, order), job) in &mut self.queue {
                if *order > after {
                    job.origin = Some(origin);
                }
            }
        }
    }

    pub fn deadline(&self) -> Option<u64> {
        self.queue.first_key_value().map(|(&(ms, _), _)| ms)
    }

    pub fn next_due(&mut self, target: u64) -> Option<Job> {
        if self.deadline().is_some_and(|ms| ms <= target) {
            let ((due, _), job) = self.queue.pop_first()?;
            self.now = due;
            Some(job)
        } else {
            self.now = self.now.max(target);
            None
        }
    }
}

pub(crate) fn apply(
    event: &Event,
    key: &str,
    records: &mut Records,
) -> Result<Option<Value>, Failure> {
    let mut value = records.read(&event.collection, key)?;
    let fields = value
        .as_object_mut()
        .ok_or(Failure(422, "record_not_object"))?;
    if !event.when.iter().all(|(k, v)| fields.get(k) == Some(v)) {
        return Err(Failure(409, "condition_failed"));
    }
    let mut budget = crate::expression::Budget::default();
    if records.expressions {
        let template = Value::Object(event.set.clone());
        let bytes = crate::actions::event_payload(&template, key, &value, records, &mut budget)?;
        let updates: Map<String, Value> =
            serde_json::from_slice(&bytes).map_err(|_| Failure(422, "expanded_json_limit"))?;
        value
            .as_object_mut()
            .ok_or(Failure(422, "record_not_object"))?
            .extend(updates);
    } else {
        fields.extend(event.set.clone());
    }
    let bytes = serde_json::to_vec(&value).map_err(|_| Failure(422, "expanded_json_limit"))?;
    if event.publish.is_none() && event.webhook_data.is_none() {
        records.store(&event.collection, key.to_owned(), bytes)?;
        return Ok(None);
    }
    let mut staged = records.clone();
    staged.store(&event.collection, key.to_owned(), bytes)?;
    if let Some(p) = &event.publish {
        crate::actions::publish_event(p, key, &value, &mut staged, &mut budget)?;
    }
    let payload = if let Some(template) = &event.webhook_data {
        let bytes = crate::actions::event_payload(template, key, &value, &staged, &mut budget)?;
        if bytes.len() > 16384 {
            return Err(Failure(422, "webhook_data_limit"));
        }
        Some(serde_json::from_slice(&bytes).map_err(|_| Failure(422, "expanded_json_limit"))?)
    } else {
        None
    };
    *records = staged;
    Ok(payload)
}
#[cfg(test)]
mod tests {
    use super::*;
    const SCENARIO: &str = include_str!("../examples/reporting-workflow.yaml");

    #[test]
    fn seeded_schedule_matches_sorted_model_across_resets() {
        let seed = crate::load(SCENARIO)
            .unwrap()
            .initial
            .unwrap()
            .flow
            .unwrap();
        for start in [1u64, 17, 0x5eed, u64::MAX] {
            let mut rng = start;
            let mut flow = seed.clone();
            let mut model = Vec::new();
            let mut now = 0;
            for step in 0..2048 {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                let n = rng >> 32;
                match n % 16 {
                    0 => {
                        flow = seed.clone();
                        model.clear();
                        now = 0;
                    }
                    1..=6 => {
                        now += n % 11;
                        // Stable sort preserves insertion order for equal deadlines.
                        model.sort_by_key(|&(due, _)| due);
                        let split = model.partition_point(|&(due, _)| due <= now);
                        let expected: Vec<_> = model.drain(..split).collect();
                        let mut observed = Vec::new();
                        while let Some(job) = flow.next_due(now) {
                            observed.push((flow.now, job.key));
                        }
                        assert_eq!(observed, expected, "seed={start} step={step}");
                    }
                    _ => {
                        let delay = 1 + n % 9;
                        flow.schedule("technical", step.to_string(), delay).unwrap();
                        model.push((now + delay, step.to_string()));
                    }
                }
                assert_eq!(
                    (flow.now, flow.status().pending),
                    (now, model.len()),
                    "seed={start} step={step}"
                );
            }
        }
    }

    #[test]
    fn capacity_is_released_and_equal_deadlines_replay_in_order() {
        let mut flow = crate::load(SCENARIO)
            .unwrap()
            .initial
            .unwrap()
            .flow
            .unwrap();
        for n in 0..256 {
            flow.schedule("technical", n.to_string(), 1).unwrap();
        }
        assert_eq!(
            flow.schedule("accept", "extra".into(), 2),
            Err(Failure(507, "event_limit"))
        );
        for n in 0..256 {
            assert_eq!(flow.next_due(1).unwrap().key, n.to_string());
        }
        assert!(flow.next_due(1).is_none());
        flow.schedule("accept", "next".into(), 1).unwrap();
        assert_eq!(flow.deadline(), Some(2));
    }
}
