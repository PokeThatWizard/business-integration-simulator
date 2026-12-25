//! Deterministic AMQP decisions. Each instance owns a broker. No network or database effects.
use crate::actions::{Action, Failure, Program, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};
type Result<T> = std::result::Result<T, Failure>;
const FULL: Failure = Failure(507, "message_capacity");
const INVALID: Failure = Failure(422, "invalid_message");
const CONFLICT: Failure = Failure(409, "message_conflict");
const MISSING: Failure = Failure(404, "destination_not_found");
const TOTAL: usize = 4 * crate::MAX_BYTES;
const COPIES: usize = 256;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Direct,
    Fanout,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    #[serde(rename = "type")]
    pub kind: Kind,
    #[serde(default)]
    pub durable: bool,
}
fn capacity() -> usize {
    64
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Queue {
    #[serde(default)]
    pub durable: bool,
    #[serde(default = "capacity")]
    pub capacity: usize,
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub exchange: String,
    pub queue: String,
    #[serde(default)]
    pub key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    exchanges: BTreeMap<String, Exchange>,
    #[serde(default)]
    queues: BTreeMap<String, Queue>,
    #[serde(default)]
    bindings: Vec<Binding>,
    #[serde(default)]
    handlers: Vec<Handler>,
    #[serde(default = "attempts")]
    max_attempts: u8,
    #[serde(default)]
    retry_ms: u64,
}
fn attempts() -> u8 {
    3
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Handler {
    queue: String,
    actions: Vec<Action>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Payload {
    pub exchange: String,
    pub key: String,
    pub body: Vec<u8>,
    pub header: Vec<u8>,
    pub persistent: bool,
    pub correlation_id: String,
    pub message_id: String,
}
impl Payload {
    fn size(&self) -> usize {
        self.body.len()
            + self.header.len()
            + self.exchange.len()
            + self.key.len()
            + self.correlation_id.len()
            + self.message_id.len()
    }
}
#[derive(Clone, Deserialize, Serialize)]
pub struct Item {
    pub id: u64,
    pub event: u64,
    pub queue: String,
    pub attempt: u8,
    pub payload: Arc<Payload>,
    due: u64,
    owner: Option<u64>,
    dead: Option<String>,
}
#[derive(Clone, Deserialize, Serialize, Default)]
pub struct State {
    exchanges: BTreeMap<String, Exchange>,
    queues: BTreeMap<String, Queue>,
    bindings: BTreeSet<Binding>,
    items: VecDeque<Item>,
    sequence: u64,
    session_id: u64,
}
#[derive(Clone)]
struct Consumer {
    session: u64,
    queue: String,
    credit: usize,
}

#[derive(Clone)]
pub struct Broker {
    state: State,
    configured: Arc<BTreeSet<Binding>>,
    pub handlers: Arc<BTreeMap<String, Program>>,
    consumers: VecDeque<Consumer>,
    sessions: BTreeSet<u64>,
    attempts: u8,
    retry_ms: u64,
}
pub fn name(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && !s.starts_with("amq.")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}
impl Config {
    pub fn install(self, data: &mut Records) -> std::result::Result<(), String> {
        if !(1..=32).contains(&self.max_attempts)
            || self.retry_ms > 86_400_000
            || self.bindings.len() > 128
            || self.handlers.len() > 32
        {
            return Err("invalid messaging limits".into());
        }
        let mut b = Broker {
            state: State::default(),
            configured: Arc::default(),
            handlers: Arc::default(),
            consumers: VecDeque::new(),
            sessions: BTreeSet::new(),
            attempts: self.max_attempts,
            retry_ms: self.retry_ms,
        };
        for (n, e) in self.exchanges {
            b.exchange(&n, e, true)
                .map_err(|_| format!("invalid exchange {n}"))?;
        }
        for (n, q) in self.queues {
            b.queue(&n, q, true)
                .map_err(|_| format!("invalid queue {n}"))?;
        }
        for binding in self.bindings {
            b.bind(binding, false)
                .map_err(|_| "invalid messaging binding")?;
        }
        b.configured = Arc::new(b.state.bindings.clone());
        let mut handlers = BTreeMap::new();
        for h in self.handlers {
            if !b.state.queues.contains_key(&h.queue) || handlers.contains_key(&h.queue) {
                return Err("unknown or duplicate handler queue".into());
            }
            handlers.insert(h.queue, Program::handler(h.actions, data)?);
        }
        b.handlers = Arc::new(handlers);
        data.broker = Some(Box::new(b));
        Ok(())
    }
}

impl Broker {
    pub fn durable(&self) -> bool {
        self.state.queues.values().any(|q| q.durable)
            || self.state.exchanges.values().any(|e| e.durable)
    }
    pub fn exists(&self, exchange: &str) -> bool {
        self.state.exchanges.contains_key(exchange)
    }
    pub fn exchange(&mut self, n: &str, e: Exchange, database: bool) -> Result<()> {
        if !name(n) || e.durable && !database {
            return Err(INVALID);
        }
        if let Some(old) = self.state.exchanges.get(n) {
            return if *old == e { Ok(()) } else { Err(CONFLICT) };
        }
        if self.state.exchanges.len() >= 32 {
            return Err(FULL);
        }
        self.state.exchanges.insert(n.into(), e);
        Ok(())
    }
    pub fn queue(&mut self, n: &str, q: Queue, database: bool) -> Result<()> {
        if !name(n) || q.durable && !database || !(1..=COPIES).contains(&q.capacity) {
            return Err(INVALID);
        }
        if let Some(old) = self.state.queues.get(n) {
            return if old.durable == q.durable {
                Ok(())
            } else {
                Err(CONFLICT)
            };
        }
        if self.state.queues.len() >= 32 {
            return Err(FULL);
        }
        self.state.queues.insert(n.into(), q);
        Ok(())
    }
    pub fn bind(&mut self, b: Binding, remove: bool) -> Result<()> {
        if !self.exists(&b.exchange)
            || !self.state.queues.contains_key(&b.queue)
            || b.key.len() > 255
        {
            return Err(MISSING);
        }
        if remove {
            if self.configured.contains(&b) {
                return Err(CONFLICT);
            }
            self.state.bindings.remove(&b);
        } else {
            if self.state.bindings.len() >= 128 && !self.state.bindings.contains(&b) {
                return Err(FULL);
            }
            self.state.bindings.insert(b);
        }
        Ok(())
    }
    fn room(&self, targets: &BTreeSet<String>, size: usize) -> Result<()> {
        if self.state.items.len() + targets.len() > COPIES
            || self
                .state
                .items
                .iter()
                .map(|m| m.payload.size())
                .sum::<usize>()
                + size * targets.len()
                > TOTAL
        {
            return Err(FULL);
        }
        for queue in targets {
            let q = self.state.queues.get(queue).ok_or(MISSING)?;
            if self
                .state
                .items
                .iter()
                .filter(|m| &m.queue == queue && m.dead.is_none())
                .count()
                >= q.capacity
            {
                return Err(FULL);
            }
        }
        Ok(())
    }
    pub fn publish(&mut self, mut p: Payload) -> Result<usize> {
        if p.body.len() > crate::MAX_BYTES
            || p.header.len() > 131072
            || p.key.len() > 255
            || p.correlation_id.len() > 255
            || p.message_id.len() > 255
        {
            return Err(INVALID);
        }
        let mut targets = BTreeSet::new();
        if p.exchange.is_empty() {
            if self.state.queues.contains_key(&p.key) {
                targets.insert(p.key.clone());
            }
        } else {
            let ex = self.state.exchanges.get(&p.exchange).ok_or(MISSING)?;
            for b in &self.state.bindings {
                if b.exchange == p.exchange && (ex.kind == Kind::Fanout || b.key == p.key) {
                    targets.insert(b.queue.clone());
                }
            }
        }
        if targets.is_empty() {
            return Ok(0);
        }
        let end = self
            .state
            .sequence
            .checked_add(targets.len() as u64)
            .ok_or(FULL)?;
        let event = self.state.sequence + 1;
        if p.header.is_empty() {
            p.message_id = format!("event-{event}");
        }
        self.room(&targets, p.size())?;
        let payload = Arc::new(p);
        for queue in &targets {
            self.state.sequence += 1;
            self.state.items.push_back(Item {
                id: self.state.sequence,
                event,
                queue: queue.clone(),
                attempt: 0,
                owner: None,
                due: 0,
                dead: None,
                payload: payload.clone(),
            });
        }
        debug_assert_eq!(end, self.state.sequence);
        Ok(targets.len())
    }
    pub fn connect(&mut self, session: u64) -> Result<()> {
        if self.sessions.len() >= 64 || !self.sessions.insert(session) {
            return Err(FULL);
        }
        Ok(())
    }
    pub fn active(&self, session: u64) -> bool {
        self.sessions.contains(&session)
    }
    pub fn subscribe(&mut self, session: u64, q: &str, credit: usize) -> Result<()> {
        if !self.state.queues.contains_key(q) {
            return Err(MISSING);
        }
        if !self.active(session)
            || self.handlers.contains_key(q)
            || self.consumers.iter().any(|c| c.session == session)
        {
            return Err(CONFLICT);
        }
        self.consumers.push_back(Consumer {
            session,
            queue: q.into(),
            credit,
        });
        Ok(())
    }
    pub fn cancel(&mut self, session: u64) {
        self.consumers.retain(|c| c.session != session);
    }
    pub fn counts(&self, q: &str, now: u64) -> Result<(u32, u32)> {
        if !self.state.queues.contains_key(q) {
            return Err(MISSING);
        }
        Ok((
            self.state
                .items
                .iter()
                .filter(|i| i.queue == q && i.owner.is_none() && i.dead.is_none() && i.due <= now)
                .count() as u32,
            self.consumers.iter().filter(|c| c.queue == q).count() as u32,
        ))
    }
    pub fn ready(&self, session: u64, now: u64) -> Option<(usize, usize)> {
        let queue = &self.consumers.iter().find(|c| c.session == session)?.queue;
        let pos = self.state.items.iter().position(|m| {
            m.queue == *queue && m.dead.is_none() && m.owner.is_none() && m.due <= now
        })?;
        let turn = self.consumers.iter().position(|c| {
            c.queue == *queue
                && self
                    .state
                    .items
                    .iter()
                    .filter(|m| m.owner == Some(c.session))
                    .count()
                    < c.credit
        })?;
        (self.consumers[turn].session == session).then_some((turn, pos))
    }
    pub fn deliver(&mut self, session: u64, now: u64, auto: bool) -> Option<Item> {
        let (turn, pos) = self.ready(session, now)?;
        let c = self.consumers.remove(turn)?;
        self.consumers.push_back(c);
        let mut item = self.state.items.remove(pos)?;
        item.attempt += 1;
        if !auto {
            // Disconnect and recovery requeue in delivery order, even after delays.
            item.owner = Some(session);
            self.state.items.push_back(item.clone());
        }
        Some(item)
    }
    fn retry(&mut self, mut item: Item, now: u64, reason: Option<&str>) {
        item.owner = None;
        item.due = now.saturating_add(self.retry_ms);
        if let Some(reason) =
            reason.or_else(|| (item.attempt >= self.attempts).then_some("attempts_exhausted"))
        {
            item.dead = Some(reason.into());
            self.state.items.push_back(item);
        } else {
            self.state.items.push_front(item);
        }
    }
    pub fn settle(
        &mut self,
        session: u64,
        ids: &[u64],
        nack: Option<bool>,
        now: u64,
    ) -> Result<()> {
        if ids.iter().any(|id| {
            !self
                .state
                .items
                .iter()
                .any(|m| m.id == *id && m.owner == Some(session))
        }) {
            return Err(CONFLICT);
        }
        for id in ids.iter().rev() {
            let index = self
                .state
                .items
                .iter()
                .position(|m| m.id == *id)
                .ok_or(CONFLICT)?;
            let item = self.state.items.remove(index).ok_or(CONFLICT)?;
            if let Some(requeue) = nack {
                self.retry(item, now, (!requeue).then_some("rejected"));
            }
        }
        Ok(())
    }
    pub fn disconnect(&mut self, session: u64, now: u64) {
        self.sessions.remove(&session);
        self.cancel(session);
        let ids = self
            .state
            .items
            .iter()
            .filter(|m| m.owner == Some(session))
            .map(|m| m.id)
            .collect::<Vec<_>>();
        self.settle(session, &ids, Some(true), now)
            .expect("unique owned copies");
    }
    pub fn pending(&self, now: u64) -> Option<&Item> {
        self.state
            .items
            .iter()
            .find(|m| m.dead.is_none() && m.due <= now && self.handlers.contains_key(&m.queue))
    }
    pub fn consumed(&mut self, id: u64, reason: Option<&str>) {
        if let Some(reason) = reason {
            if let Some(m) = self.state.items.iter_mut().find(|m| m.id == id) {
                m.dead = Some(reason.into());
            }
        } else {
            self.state.items.retain(|m| m.id != id);
        }
    }
    pub fn checkpoint(&self) -> State {
        let mut s = self.state.clone();
        s.queues.retain(|_, q| q.durable);
        s.exchanges.retain(|_, e| e.durable);
        s.bindings
            .retain(|b| s.queues.contains_key(&b.queue) && s.exchanges.contains_key(&b.exchange));
        s.items
            .retain(|m| s.queues.contains_key(&m.queue) && m.payload.persistent);
        s
    }
    pub fn restore(&mut self, s: State, now: u64) -> std::result::Result<(), String> {
        let invalid = "invalid saved messaging state";
        for (n, e) in s.exchanges {
            if !e.durable {
                return Err(invalid.into());
            }
            self.exchange(&n, e, true).map_err(|_| invalid)?;
        }
        for (n, q) in s.queues {
            if !q.durable {
                return Err(invalid.into());
            }
            self.queue(&n, q, true).map_err(|_| invalid)?;
        }
        for b in s.bindings {
            self.bind(b, false).map_err(|_| invalid)?;
        }
        if s.items.len() > COPIES {
            return Err(invalid.into());
        }
        self.state.sequence = s.sequence;
        self.state.session_id = s.session_id;
        let mut ids = BTreeSet::new();
        let mut outstanding = Vec::new();
        for item in s.items {
            if !ids.insert(item.id)
                || item.event == 0
                || item.event > item.id
                || item.id > s.sequence
                || item.attempt > self.attempts
                || item.owner.is_some_and(|s| {
                    s == 0 || s > self.state.session_id || item.attempt == 0 || item.dead.is_some()
                })
                || item.payload.key.len() > 255
                || item.payload.message_id.len() > 255
                || item.payload.correlation_id.len() > 255
                || !item.payload.persistent
                || !self
                    .state
                    .queues
                    .get(&item.queue)
                    .is_some_and(|q| q.durable)
                || item.payload.body.len() > crate::MAX_BYTES
                || item.payload.header.len() > 131072
                || (item.dead.is_none() && item.owner.is_none() && item.attempt >= self.attempts)
            {
                return Err(invalid.into());
            }
            if item.owner.is_some() {
                outstanding.push(item.id);
            }
            self.state.items.push_back(item);
        }
        self.room(&BTreeSet::new(), 0).map_err(|_| invalid)?;
        for (name, q) in &self.state.queues {
            if self
                .state
                .items
                .iter()
                .filter(|m| m.queue == *name && m.dead.is_none())
                .count()
                > q.capacity
            {
                return Err(invalid.into());
            }
        }
        for id in outstanding.into_iter().rev() {
            let pos = self
                .state
                .items
                .iter()
                .position(|m| m.id == id)
                .ok_or(invalid)?;
            let item = self.state.items.remove(pos).ok_or(invalid)?;
            self.retry(item, now, None);
        }
        Ok(())
    }

    pub fn open(&mut self) -> Result<u64> {
        let id = self.state.session_id.checked_add(1).ok_or(FULL)?;
        self.connect(id)?;
        self.state.session_id = id;
        Ok(id)
    }
    pub fn view(&self, generation: u64, now: u64) -> Value {
        let items:Vec<_>=self.state.items.iter().map(|m|{
            let p=&m.payload;
            let state=if m.dead.is_some(){"dead"}else if m.owner.is_some(){"outstanding"}else if m.due>now{"delayed"}else{"ready"};
            json!({"id":m.id,"event":m.event,"queue":m.queue,"attempt":m.attempt,"state":state,"reason":m.dead,"session":m.owner,"due_ms":m.due,"exchange":p.exchange,"routing_key":p.key,"message_id":p.message_id,"correlation_id":p.correlation_id,"bytes":p.body.len(),"preview":String::from_utf8_lossy(&p.body[..p.body.len().min(512)])})
        }).collect();
        let consumers: Vec<_> = self
            .consumers
            .iter()
            .map(|c| json!({"session":c.session,"queue":c.queue,"credit":c.credit}))
            .collect();
        json!({"generation":generation,"now_ms":now,"queues":self.state.queues,"exchanges":self.state.exchanges,"bindings":self.state.bindings,"consumers":consumers,"copies":items,"max_attempts":self.attempts,"retry_ms":self.retry_ms})
    }
    pub fn control(&mut self, control: Command, now: u64, db: bool) -> Result<()> {
        match control {
            Command::Disconnect { session } if self.active(session) => {
                self.disconnect(session, now)
            }
            Command::Disconnect { .. } => return Err(CONFLICT),
            Command::Exchange { name, definition } => self.exchange(&name, definition, db)?,
            Command::Queue { name, definition } => self.queue(&name, definition, db)?,
            Command::Bind { binding } => self.bind(binding, false)?,
            Command::Unbind { binding } => self.bind(binding, true)?,
            Command::Copy {
                id,
                attempt,
                action,
            } => {
                let pos = self
                    .state
                    .items
                    .iter()
                    .position(|m| m.id == id && m.attempt == attempt)
                    .ok_or(CONFLICT)?;
                let mut m = self.state.items[pos].clone();
                match action {
                    Operation::Drop if m.owner.is_none() => {
                        self.state.items.remove(pos);
                    }
                    Operation::Delay { ms } if m.owner.is_none() && m.dead.is_none() && ms > 0 => {
                        self.state.items[pos].due = now.checked_add(ms).ok_or(INVALID)?;
                    }
                    Operation::Duplicate => {
                        self.room(&BTreeSet::from([m.queue.clone()]), m.payload.size())?;
                        self.state.sequence = self.state.sequence.checked_add(1).ok_or(FULL)?;
                        m.id = self.state.sequence;
                        m.owner = None;
                        m.dead = None;
                        m.attempt = 0;
                        m.due = 0;
                        self.state.items.push_back(m);
                    }
                    Operation::Redeliver => {
                        if m.attempt >= self.attempts {
                            return Err(CONFLICT);
                        }
                        if let Some(session) = m.owner {
                            self.disconnect(session, now);
                        }
                        let current = self
                            .state
                            .items
                            .iter_mut()
                            .find(|i| i.id == id)
                            .ok_or(CONFLICT)?;
                        current.dead = None;
                        current.due = 0;
                    }
                    _ => return Err(CONFLICT),
                }
            }
        }
        Ok(())
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub generation: u64,
    pub command: Command,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Disconnect {
        session: u64,
    },
    Copy {
        id: u64,
        attempt: u8,
        action: Operation,
    },
    Exchange {
        name: String,
        definition: Exchange,
    },
    Queue {
        name: String,
        definition: Queue,
    },
    Bind {
        binding: Binding,
    },
    Unbind {
        binding: Binding,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Drop,
    Delay { ms: u64 },
    Duplicate,
    Redeliver,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publication {
    pub exchange: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub correlation_id: String,
    pub json: Value,
}
pub fn event_template(value: &Value, data: &Records) -> std::result::Result<(), String> {
    if data.expressions {
        crate::expression::template(value, crate::expression::Scope::Event, data)?
    }
    fn validate(v: &Value, expr: bool) -> bool {
        match v {
            Value::String(s) if s.contains("${") => {
                s == "${event.key}"
                    || s.strip_prefix("${record.")
                        .and_then(|v| v.strip_suffix('}'))
                        .is_some_and(name)
            }
            Value::Array(a) => a.iter().all(|v| validate(v, expr)),
            Value::Object(o) if expr && o.contains_key("$expr") => true,
            Value::Object(o) => o.values().all(|v| validate(v, expr)),
            _ => true,
        }
    }
    if !validate(value, data.expressions) {
        return Err("invalid event publication reference".into());
    }
    Ok(())
}
impl Publication {
    pub fn validate_event(&self, data: &Records) -> std::result::Result<(), String> {
        event_template(&self.json, data)?;
        event_template(&Value::String(self.correlation_id.clone()), data)?;
        self.validate(data)
    }
    pub fn validate(&self, data: &Records) -> std::result::Result<(), String> {
        if self.key.len() > 255
            || self.correlation_id.len() > 255
            || !data
                .broker
                .as_ref()
                .is_some_and(|b| b.exists(&self.exchange))
        {
            return Err(
                "publish requires a declared schema 4 or 5 exchange and bounded key and correlation"
                    .into(),
            );
        }
        Ok(())
    }
    pub fn send(&self, data: &mut Records, body: Vec<u8>, correlation_id: String) -> Result<()> {
        let n = data.broker.as_mut().ok_or(MISSING)?.publish(Payload {
            exchange: self.exchange.clone(),
            key: self.key.clone(),
            body,
            header: vec![],
            persistent: true,
            correlation_id,
            message_id: String::new(),
        })?;
        if n == 0 {
            return Err(Failure(409, "unroutable_message"));
        }
        Ok(())
    }
}

impl Command {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Copy { action, .. } => match action {
                Operation::Drop => "drop",
                Operation::Duplicate => "duplicate",
                Operation::Delay { .. } => "delay",
                Operation::Redeliver => "redeliver",
            },
            Self::Disconnect { .. } => "disconnect",
            Self::Exchange { .. } => "exchange",
            Self::Queue { .. } => "queue",
            Self::Bind { .. } => "bind",
            Self::Unbind { .. } => "unbind",
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    generation: u64,
    queue: String,
    state: String,
    count: usize,
    attempt: Option<u8>,
    correlation_id: Option<String>,
}
impl Expectation {
    pub fn check(&self, view: &Value) -> Result<Value> {
        if view["generation"] != self.generation {
            return Err(Failure(409, "instance_reset"));
        }
        if view["queues"].get(&self.queue).is_none()
            || !matches!(
                self.state.as_str(),
                "ready" | "outstanding" | "delayed" | "dead"
            )
            || self.count > COPIES
        {
            return Err(Failure(400, "invalid_message_expectation"));
        }
        let actual = view["copies"]
            .as_array()
            .ok_or(INVALID)?
            .iter()
            .filter(|m| {
                m["queue"] == self.queue
                    && m["state"] == self.state
                    && self.attempt.is_none_or(|a| m["attempt"] == a)
                    && self
                        .correlation_id
                        .as_ref()
                        .is_none_or(|c| m["correlation_id"] == *c)
            })
            .count();
        Ok(
            json!({"passed":actual==self.count,"actual":actual,"expected":self.count,"generation":self.generation}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn broker() -> Box<Broker> {
        let mut data = Records::default();
        let cfg: Config = serde_json::from_value(json!({"queues":{"q":{"capacity":8}}})).unwrap();
        cfg.install(&mut data).unwrap();
        let mut b = data.broker.unwrap();
        b.connect(1).unwrap();
        b.subscribe(1, "q", 1).unwrap();
        b
    }
    fn payload(i: u64) -> Payload {
        Payload {
            exchange: String::new(),
            key: "q".into(),
            body: i.to_be_bytes().to_vec(),
            header: vec![],
            persistent: false,
            correlation_id: String::new(),
            message_id: String::new(),
        }
    }
    #[test]
    fn seeded_fifo_matches_independent_model() {
        for mut seed in [42u64, 5, 111, 2000] {
            let mut b = broker();
            let mut model = VecDeque::new();
            for i in 0..2048 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                match seed >> 62 {
                    0 | 1 if model.len() < 8 => {
                        b.publish(payload(i)).unwrap();
                        model.push_back((i, 0u8));
                    }
                    2 | 3 => {
                        if let Some((id, attempt)) = model.pop_front() {
                            let item = b.deliver(1, 0, false).unwrap();
                            assert_eq!(item.payload.body, id.to_be_bytes());
                            assert_eq!(item.attempt, attempt + 1);
                            assert!(b.deliver(1, 0, false).is_none());
                            assert!(b.settle(2, &[item.id], None, 0).is_err());
                            let retry = seed >> 62 == 3 && attempt < 2;
                            b.settle(1, &[item.id], retry.then_some(true), 0).unwrap();
                            if retry {
                                model.push_front((id, attempt + 1));
                            }
                        }
                    }
                    _ => assert!(b.publish(payload(i)).is_err()),
                }
                assert_eq!(b.counts("q", 0).unwrap().0 as usize, model.len());
            }
        }
    }
    #[test]
    fn disconnect_preserves_delivery_order_across_a_delay() {
        let mut b = broker();
        b.cancel(1);
        b.subscribe(1, "q", 2).unwrap();
        b.publish(payload(1)).unwrap();
        b.publish(payload(2)).unwrap();
        b.state.items[0].due = 10;
        let first = b.deliver(1, 0, false).unwrap();
        let second = b.deliver(1, 10, false).unwrap();
        assert_eq!(first.payload.body, 2u64.to_be_bytes());
        b.disconnect(1, 10);
        b.connect(2).unwrap();
        b.subscribe(2, "q", 1).unwrap();
        for expected in [first, second] {
            let retry = b.deliver(2, 10, true).unwrap();
            assert_eq!((retry.id, retry.attempt), (expected.id, 2));
        }
        assert!(b.state.items.is_empty());
    }
    #[test]
    fn round_robin_and_retry_deadline() {
        let mut b = broker();
        b.retry_ms = 10;
        b.attempts = 2;
        b.connect(2).unwrap();
        b.subscribe(2, "q", 1).unwrap();
        b.publish(payload(1)).unwrap();
        b.publish(payload(2)).unwrap();
        assert!(b.deliver(2, 0, false).is_none());
        let a = b.deliver(1, 0, false).unwrap();
        let other = b.deliver(2, 0, true).unwrap();
        assert_ne!(a.id, other.id);
        b.disconnect(1, 0);
        assert!(b.deliver(2, 9, false).is_none());
        assert_eq!(b.deliver(2, 10, false).unwrap().id, a.id);
        b.disconnect(2, 10);
        assert_eq!(b.view(0, 20)["copies"][0]["state"], "dead");
    }
}
