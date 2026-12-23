use crate::{
    MAX_BYTES,
    config::{ResponseDef, check_name},
    engine::Reply,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const MAX_RECORDS: usize = 1024;
const MAX_STORAGE: usize = 4 * MAX_BYTES;
const MAX_ACTIONS: usize = 16;

pub(crate) type Initial = BTreeMap<String, BTreeMap<String, Value>>;
type Collection = BTreeMap<String, Arc<[u8]>>;

// Keep immutable handles until after the instance lock is released. JSON text
// also preserves integers outside the browser's exact numeric range.
pub(crate) struct RecordText(Arc<[u8]>);

impl serde::Serialize for RecordText {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let text = std::str::from_utf8(&self.0).map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(text)
    }
}

pub(crate) type Collections = BTreeMap<String, BTreeMap<String, RecordText>>;

#[derive(Clone, Default)]
pub(crate) struct Records {
    pub flow: Option<crate::workflow::Flow>,
    collections: BTreeMap<String, Collection>,
    pub count: usize,
    bytes: usize,
    sequence: u64,
}

pub(crate) fn valid_key(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && !matches!(s, "." | "..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
}

#[derive(Debug, PartialEq)]
pub(crate) struct Failure(pub u16, pub &'static str);
const LIMIT: Failure = Failure(507, "instance_capacity");
const INVALID: Failure = Failure(422, "invalid_record_key");
const TOO_LARGE: Failure = Failure(422, "expanded_json_limit");

#[derive(serde::Serialize, Deserialize)]
pub(crate) struct Checkpoint {
    collections: BTreeMap<String, BTreeMap<String, String>>,
    sequence: u64,
    flow: Option<crate::workflow::Checkpoint>,
}

impl Records {
    pub fn checkpoint(&self) -> Result<Checkpoint, Failure> {
        let mut collections = BTreeMap::new();
        for (name, items) in &self.collections {
            let mut rows = BTreeMap::new();
            for (key, value) in items {
                let text = std::str::from_utf8(value).map_err(|_| crate::storage::FAILED)?;
                rows.insert(key.clone(), text.to_owned());
            }
            collections.insert(name.clone(), rows);
        }
        Ok(Checkpoint {
            collections,
            sequence: self.sequence,
            flow: self.flow.as_ref().map(|f| f.checkpoint()),
        })
    }

    pub fn restore(&self, saved: Checkpoint, routes: usize) -> Result<Self, String> {
        if saved.collections.keys().ne(self.collections.keys()) {
            return Err("incompatible stored collections".into());
        }
        let mut data = Records {
            sequence: saved.sequence,
            flow: self.flow.clone(),
            ..Records::default()
        };
        match (&mut data.flow, saved.flow) {
            (Some(flow), Some(state)) => flow.restore(state, routes)?,
            (None, None) => {}
            _ => return Err("incompatible stored workflow".into()),
        }
        for (name, items) in saved.collections {
            data.collections.insert(name.clone(), Collection::new());
            for (key, text) in items {
                if !valid_key(&key) || serde_json::from_str::<Value>(&text).is_err() {
                    return Err("invalid stored record".into());
                }
                data.store(&name, key, text.into_bytes())
                    .map_err(|e| e.1.to_string())?;
            }
        }
        Ok(data)
    }

    pub fn snapshot(&self) -> Collections {
        self.collections
            .iter()
            .map(|(name, items)| {
                let values = items
                    .iter()
                    .map(|(key, value)| (key.clone(), RecordText(value.clone())))
                    .collect();
                (name.clone(), values)
            })
            .collect()
    }

    pub fn new(initial: Initial) -> Result<Self, String> {
        if initial.len() > 128 {
            return Err("initial_data exceeds 128 collections".into());
        }
        let mut records = Self::default();
        for (collection, items) in initial {
            check_name(&collection).map_err(|e| format!("initial_data.{collection}: {e}"))?;
            records
                .collections
                .insert(collection.clone(), Collection::new());
            for (key, value) in items {
                if !valid_key(&key) {
                    return Err(format!("invalid initial_data.{collection} key {key:?}"));
                }
                let bytes = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
                records
                    .store(&collection, key, bytes)
                    .map_err(|e| format!("initial_data: {}", e.1))?;
            }
        }
        Ok(records)
    }

    pub fn has_collection(&self, name: &str) -> bool {
        self.collections.contains_key(name)
    }

    pub fn read(&self, collection: &str, key: &str) -> Result<Value, Failure> {
        let bytes = self
            .collections
            .get(collection)
            .and_then(|c| c.get(key))
            .ok_or(Failure(404, "record_not_found"))?;
        serde_json::from_slice(bytes).map_err(|_| TOO_LARGE)
    }

    pub fn store(&mut self, collection: &str, key: String, data: Vec<u8>) -> Result<(), Failure> {
        if data.len() > MAX_BYTES {
            return Err(TOO_LARGE);
        }
        let map = self.collections.get_mut(collection).ok_or(INVALID)?;
        let prior = map.get(&key);
        let count = self.count + usize::from(prior.is_none());
        let bytes = self.bytes - prior.map_or(0, |v| v.len()) + data.len();
        if count > MAX_RECORDS || bytes > MAX_STORAGE {
            return Err(LIMIT);
        }
        map.insert(key, data.into());
        self.count = count;
        self.bytes = bytes;
        Ok(())
    }

    fn generate(&mut self) -> Result<String, Failure> {
        loop {
            self.sequence = self.sequence.checked_add(1).ok_or(LIMIT)?;
            let id = self.sequence.to_string();
            if !self.collections.values().any(|map| map.contains_key(&id)) {
                return Ok(id);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Action {
    GenerateId {
        #[serde(rename = "as")]
        name: String,
    },
    Store {
        collection: String,
        key: String,
        value: Value,
    },
    Retrieve {
        collection: String,
        key: String,
        #[serde(rename = "as")]
        name: String,
    },
    List {
        collection: String,
        #[serde(rename = "as")]
        name: String,
    },
    Schedule {
        event: String,
        key: String,
        after_ms: u64,
    },
    Respond(ResponseDef),
}

pub(crate) enum Program {
    Static(Reply),
    Managed {
        steps: Vec<Action>,
        response: ResponseDef,
        needs_body: bool,
    },
}

// References must occupy the complete scalar and point backwards in action order.
struct Scope<'a> {
    initial: &'a Records,
    capture: &'a [&'a str],
    vars: BTreeSet<String>,
    needs_body: bool,
}

impl Scope<'_> {
    fn define(&mut self, name: &str) -> Result<(), String> {
        check_name(name)?;
        if !self.vars.insert(name.into()) {
            return Err(format!("duplicate variable {name}"));
        }
        Ok(())
    }

    fn reference(&mut self, s: &str) -> Result<(), String> {
        if !s.contains("${") {
            return Ok(());
        }
        match s {
            _ if path_name(s).is_some_and(|k| self.capture.contains(&k)) => Ok(()),
            "${request.body}" => {
                self.needs_body = true;
                Ok(())
            }
            _ if variable(s).is_some_and(|name| self.vars.contains(name)) => Ok(()),
            _ => Err(format!("invalid or unavailable reference {s:?}")),
        }
    }

    fn template(&mut self, value: &Value) -> Result<(), String> {
        match value {
            Value::String(s) => self.reference(s),
            Value::Array(items) => items.iter().try_for_each(|v| self.template(v)),
            Value::Object(map) => map.values().try_for_each(|v| self.template(v)),
            _ => Ok(()),
        }
    }

    fn record(&mut self, collection: &str, key: &str) -> Result<(), String> {
        if !self.initial.collections.contains_key(collection) {
            return Err(format!("unknown collection {collection:?}"));
        }
        if !valid_key(key) && !key.starts_with("${") {
            return Err("invalid record key".into());
        }
        self.reference(key)
    }

    fn step(&mut self, action: &Action) -> Result<(), String> {
        match action {
            Action::GenerateId { name } => self.define(name),
            Action::Store {
                collection,
                key,
                value,
            } => {
                self.record(collection, key)?;
                self.template(value)
            }
            Action::Retrieve {
                collection,
                key,
                name,
            } => {
                self.record(collection, key)?;
                self.define(name)
            }
            Action::List { collection, name } => {
                if self.initial.flow.is_none() {
                    return Err("list requires schema 3".into());
                }
                if !self.initial.has_collection(collection) {
                    return Err("unknown collection".into());
                }
                self.define(name)
            }
            Action::Schedule {
                event,
                key,
                after_ms,
            } => {
                let flow = self
                    .initial
                    .flow
                    .as_ref()
                    .ok_or("schedule requires schema 3")?;
                let def = flow
                    .definition
                    .events
                    .get(event)
                    .ok_or_else(|| format!("unknown event {event:?}"))?;
                if *after_ms == 0 {
                    return Err("after_ms must be positive".into());
                }
                self.record(&def.collection, key)
            }
            Action::Respond(_) => Err("respond must occur exactly once, last".into()),
        }
    }
}

pub(crate) fn path_name(s: &str) -> Option<&str> {
    s.strip_prefix("${request.path.")?.strip_suffix('}')
}

fn variable(s: &str) -> Option<&str> {
    s.strip_prefix("${vars.")?.strip_suffix('}')
}

impl Program {
    pub fn compile(
        mut actions: Vec<Action>,
        initial: Option<&Records>,
        capture: &[&str],
    ) -> Result<Self, String> {
        if actions.len() > MAX_ACTIONS {
            return Err("actions exceeds 16 entries".into());
        }
        let Some(Action::Respond(response)) = actions.pop() else {
            return Err("actions must end with respond".into());
        };
        let Some(initial) = initial else {
            if !actions.is_empty() {
                return Err("schema 1 requires exactly one respond action".into());
            }
            return response
                .prepare()
                .map(Self::Static)
                .map_err(|e| format!("actions[0].respond.{e}"));
        };
        let mut scope = Scope {
            initial,
            capture,
            vars: BTreeSet::new(),
            needs_body: false,
        };
        for (index, action) in actions.iter().enumerate() {
            scope
                .step(action)
                .map_err(|e| format!("actions[{index}]: {e}"))?;
        }
        response
            .validate()
            .map_err(|e| format!("actions[{}].respond.{e}", actions.len()))?;
        if let Some(value) = &response.json {
            scope.template(value)?;
        }
        Ok(Self::Managed {
            steps: actions,
            response,
            needs_body: scope.needs_body,
        })
    }

    pub fn delay_ms(&self) -> u32 {
        match self {
            Self::Static(reply) => reply.delay_ms,
            Self::Managed { response, .. } => response.delay_ms,
        }
    }

    pub fn needs_body(&self) -> bool {
        matches!(
            self,
            Self::Managed {
                needs_body: true,
                ..
            }
        )
    }

    pub fn execute(
        &self,
        records: Option<&mut Records>,
        path: &crate::engine::Fields,
        body: Option<&Value>,
    ) -> Result<Reply, Failure> {
        let (steps, response) = match self {
            Self::Static(reply) => return Ok(reply.clone()),
            Self::Managed {
                steps, response, ..
            } => (steps, response),
        };
        let records = records.ok_or(Failure(500, "invalid_program"))?;
        let mut retrieval_budget = MAX_STORAGE;
        let mut bindings = Bindings {
            path,
            body,
            vars: BTreeMap::new(),
        };
        // Copy only the bounded index when writing. Existing payloads are immutable and shared.
        let mut staged = steps
            .iter()
            .any(|a| {
                matches!(
                    a,
                    Action::Store { .. } | Action::GenerateId { .. } | Action::Schedule { .. }
                )
            })
            .then(|| records.clone());
        for step in steps {
            let state = staged.as_mut().unwrap_or(records);
            match step {
                Action::GenerateId { name } => {
                    bindings.vars.insert(name, Value::String(state.generate()?));
                }
                Action::Store {
                    collection,
                    key,
                    value,
                } => {
                    state.store(collection, bindings.key(key)?, bindings.render(value)?)?;
                }
                Action::Retrieve {
                    collection,
                    key,
                    name,
                } => {
                    let key = bindings.key(key)?;
                    let bytes = state
                        .collections
                        .get(collection)
                        .and_then(|c| c.get(&key))
                        .ok_or(Failure(404, "record_not_found"))?;
                    retrieval_budget =
                        retrieval_budget.checked_sub(bytes.len()).ok_or(TOO_LARGE)?;
                    bindings
                        .vars
                        .insert(name, serde_json::from_slice(bytes).map_err(|_| TOO_LARGE)?);
                }
                Action::List { collection, name } => {
                    let items = state.collections.get(collection).ok_or(INVALID)?;
                    let mut values = serde_json::Map::new();
                    for (key, bytes) in items {
                        retrieval_budget =
                            retrieval_budget.checked_sub(bytes.len()).ok_or(TOO_LARGE)?;
                        values.insert(
                            key.clone(),
                            serde_json::from_slice(bytes).map_err(|_| TOO_LARGE)?,
                        );
                    }
                    bindings.vars.insert(name, Value::Object(values));
                }
                Action::Schedule {
                    event,
                    key,
                    after_ms,
                } => {
                    state
                        .flow
                        .as_mut()
                        .ok_or(Failure(500, "invalid_program"))?
                        .schedule(event, bindings.key(key)?, *after_ms)?;
                }
                Action::Respond(_) => return Err(Failure(500, "invalid_program")),
            }
        }
        let json = response
            .json
            .as_ref()
            .map(|value| bindings.render(value))
            .transpose()?;
        if let Some(next) = staged {
            *records = next;
        }
        Ok(Reply {
            status: response.status,
            delay_ms: response.delay_ms,
            fault: response.fault,
            json,
        })
    }
}

struct Bindings<'a> {
    path: &'a crate::engine::Fields,
    body: Option<&'a Value>,
    vars: BTreeMap<&'a str, Value>,
}

impl Bindings<'_> {
    fn lookup(&self, s: &str) -> Result<&Value, Failure> {
        if s == "${request.body}" {
            return self.body.ok_or(Failure(400, "missing_json"));
        }
        variable(s)
            .and_then(|name| self.vars.get(name))
            .ok_or(INVALID)
    }

    fn key(&self, s: &str) -> Result<String, Failure> {
        let value = match s {
            _ if let Some(name) = path_name(s) => self.path.get(name).ok_or(INVALID)?.as_str(),
            s if s.starts_with("${") => self.lookup(s)?.as_str().ok_or(INVALID)?,
            _ => s,
        };
        if !valid_key(value) {
            return Err(INVALID);
        }
        Ok(value.into())
    }

    fn render(&self, template: &Value) -> Result<Vec<u8>, Failure> {
        let mut value = template.clone();
        let mut remaining = MAX_BYTES;
        self.expand(&mut value, &mut remaining)?;
        let bytes = serde_json::to_vec(&value).map_err(|_| TOO_LARGE)?;
        // Reject values that could not be decoded on the next retrieval (nesting limit).
        if bytes.len() > MAX_BYTES || serde_json::from_slice::<Value>(&bytes).is_err() {
            return Err(TOO_LARGE);
        }
        Ok(bytes)
    }

    fn expand(&self, value: &mut Value, remaining: &mut usize) -> Result<(), Failure> {
        match value {
            Value::String(s) if path_name(s).is_some() => {
                *s = self.key(s)?;
                *remaining = remaining.checked_sub(s.len() + 2).ok_or(TOO_LARGE)?;
            }
            Value::String(s) if s.starts_with("${") => {
                let data = self.lookup(s)?;
                let len = serde_json::to_vec(data).map_err(|_| TOO_LARGE)?.len();
                *remaining = remaining.checked_sub(len).ok_or(TOO_LARGE)?;
                // Never evaluate inserted user data as another template.
                *value = data.clone();
            }
            Value::Array(items) => {
                for item in items {
                    self.expand(item, remaining)?;
                }
            }
            Value::Object(map) => {
                for item in map.values_mut() {
                    self.expand(item, remaining)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overwrites_release_capacity_and_failed_writes_do_not_mutate() {
        let mut records = Records::new(BTreeMap::from([("c".into(), BTreeMap::new())])).unwrap();
        for n in 0..4 {
            records
                .store("c", n.to_string(), vec![b'0'; MAX_BYTES])
                .unwrap();
        }
        assert_eq!(records.store("c", "no".into(), vec![0]), Err(LIMIT));
        assert_eq!(records.count, 4);
        records.store("c", "0".into(), vec![b'1']).unwrap();
        assert_eq!(records.bytes, 3 * MAX_BYTES + 1);
        records.store("c", "ok".into(), vec![b'2']).unwrap();
        assert_eq!(records.count, 5);
    }
}
