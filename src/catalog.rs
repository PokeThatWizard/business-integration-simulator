//! The latest definition for a name is replaceable. Instances hold their own Arc.
use crate::{Scenario, actions::Failure, storage::Store};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

const LIMIT: usize = 32;
const NOT_FOUND: Failure = Failure(404, "scenario_not_found");
const STALE: Failure = Failure(409, "revision_conflict");
const UNAVAILABLE: Failure = Failure(500, "catalog_unavailable");

pub(crate) struct Revision {
    pub scenario: Scenario,
    pub document: String,
    pub revision: u64,
}

#[derive(Default, Clone)]
pub(crate) struct Policy {
    pub transforms: crate::TransformPolicy,
    pub destinations: Option<Arc<crate::webhook::Destinations>>,
    pub strict: bool,
    pub webhooks: bool,
    pub database: bool,
}

impl Policy {
    pub fn check(&self, scenario: &Scenario) -> Result<(), String> {
        if !self.database
            && scenario
                .initial
                .as_ref()
                .and_then(|s| s.broker.as_ref())
                .is_some_and(|b| b.durable())
        {
            return Err("durable topology requires --database".into());
        }
        if let Some(flow) = scenario.initial.as_ref().and_then(|s| s.flow.as_ref()) {
            for target in flow
                .definition
                .events
                .values()
                .filter_map(|e| e.webhook.as_ref())
            {
                if !target.approved(self.destinations.as_deref()) {
                    return Err("unapproved webhook destination".into());
                }
            }
        }
        Ok(())
    }

    pub fn compile(&self, document: &str) -> Result<Scenario, String> {
        let recovered = crate::Project::recover(document)?;
        let document = recovered.as_deref().unwrap_or(document);
        let scenario = crate::config::load_approved(document, None, self.strict, &self.transforms)?;
        if !self.webhooks
            && scenario
                .initial
                .as_ref()
                .and_then(|seed| seed.flow.as_ref())
                .is_some_and(|f| f.definition.events.values().any(|e| e.webhook.is_some()))
        {
            return Err("catalog callbacks require --catalog-webhooks".into());
        }
        self.check(&scenario)?;
        Ok(scenario)
    }
}

#[derive(Default)]
pub(crate) struct Catalog {
    entries: Mutex<Entries>,
    store: Option<Arc<Store>>,
}

#[derive(Default)]
struct Entries {
    last: u64,
    current: BTreeMap<String, Arc<Revision>>,
}

#[derive(Serialize)]
pub(crate) struct Listing {
    name: String,
    revision: u64,
}

impl Revision {
    fn listing(&self) -> Listing {
        Listing {
            name: self.scenario.name.clone(),
            revision: self.revision,
        }
    }
}

impl Catalog {
    pub fn recover(
        store: Arc<Store>,
        policy: Policy,
        last: u64,
        rows: Vec<(String, String, u64)>,
    ) -> Result<Self, String> {
        if rows.len() > LIMIT {
            return Err("catalog exceeds limit".into());
        }
        let mut current = BTreeMap::new();
        for (name, document, revision) in rows {
            let scenario = policy.compile(&document)?;
            if scenario.name != name || revision == 0 || revision > last {
                return Err("invalid stored scenario revision".into());
            }
            current.insert(
                name,
                Arc::new(Revision {
                    scenario,
                    document,
                    revision,
                }),
            );
        }
        Ok(Self {
            entries: Mutex::new(Entries { last, current }),
            store: Some(store),
        })
    }

    pub fn list(&self) -> Result<Vec<Listing>, Failure> {
        Ok(self
            .entries
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .current
            .values()
            .map(|r| r.listing())
            .collect())
    }

    pub fn get(&self, name: &str, expected: Option<u64>) -> Result<Arc<Revision>, Failure> {
        let entries = self.entries.lock().map_err(|_| UNAVAILABLE)?;
        let value = entries.current.get(name).ok_or(NOT_FOUND)?;
        if expected.is_some_and(|n| n != value.revision) {
            return Err(STALE);
        }
        Ok(value.clone())
    }

    pub fn save(
        &self,
        scenario: Scenario,
        document: String,
        expected: u64,
    ) -> Result<Listing, Failure> {
        let mut entries = self.entries.lock().map_err(|_| UNAVAILABLE)?;
        let name = scenario.name.clone();
        let prior = entries.current.get(&name);
        if prior.map_or(0, |v| v.revision) != expected {
            return Err(STALE);
        }
        if prior.is_none() && entries.current.len() >= LIMIT {
            return Err(Failure(409, "catalog_limit"));
        }
        let revision = entries
            .last
            .checked_add(1)
            .ok_or(Failure(507, "sequence_exhausted"))?;
        if let Some(store) = &self.store {
            store.put(&name, &document, revision)?;
        }
        let value = Arc::new(Revision {
            scenario,
            document,
            revision,
        });
        entries.last = revision;
        entries.current.insert(name, value.clone());
        Ok(value.listing())
    }

    pub fn delete(&self, name: &str, expected: u64) -> Result<(), Failure> {
        let mut entries = self.entries.lock().map_err(|_| UNAVAILABLE)?;
        if entries.current.get(name).ok_or(NOT_FOUND)?.revision != expected {
            return Err(STALE);
        }
        if let Some(store) = &self.store {
            store.remove(name)?;
        }
        entries.current.remove(name);
        Ok(())
    }
}
