//! The in-memory store: the port's meaning written as plainly as it can be, two `BTreeMap`s. It
//! is the model the property test holds SQLite to, and a fake for tests that need a store.

use std::collections::BTreeMap;

use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::{SessionKey, SessionRecord};

use super::port::{Failure, FullStore, HarnessFacts};

#[derive(Debug, Default)]
pub(crate) struct FakeStore {
    sessions: BTreeMap<SessionId, SessionRecord>,
    facts: BTreeMap<HarnessId, HarnessFacts>,
    made: u64,
}

impl FakeStore {
    /// The id of a harness session, made on first sight with `kept` as said.
    fn found_or_made(
        &mut self,
        harness: &HarnessId,
        session: &str,
        cwd: &str,
        kept: bool,
    ) -> SessionId {
        if let Some(id) = self.by_pair(harness, session) {
            return id.clone();
        }
        self.made += 1;
        let id = SessionId::new(format!("fake-{}", self.made));
        let record = SessionRecord {
            id: id.clone(),
            harness: harness.clone(),
            harness_session: session.to_owned(),
            cwd: cwd.to_owned(),
            title: None,
            kept,
        };
        self.sessions.insert(id.clone(), record);
        id
    }

    fn by_pair(&self, harness: &HarnessId, harness_session: &str) -> Option<&SessionId> {
        self.sessions
            .values()
            .find(|r| &r.harness == harness && r.harness_session == harness_session)
            .map(|r| &r.id)
    }
}

impl FullStore for FakeStore {
    fn id_for(
        &mut self,
        harness: &HarnessId,
        session: &str,
        cwd: &str,
    ) -> Result<SessionId, Failure> {
        Ok(self.found_or_made(harness, session, cwd, false))
    }

    /// The meaning of a page: `id_for` then `get` for each key, one by one, in order, each one
    /// made here kept (its harness listed it).
    fn records(&mut self, keys: &[SessionKey]) -> Result<Vec<SessionRecord>, Failure> {
        let mut records = Vec::with_capacity(keys.len());
        for key in keys {
            let id = self.found_or_made(&key.harness, &key.harness_session, &key.cwd, true);
            records.extend(self.sessions.get(&id).cloned());
        }
        Ok(records)
    }

    fn find(&self, harness: &HarnessId, session: &str) -> Result<Option<SessionId>, Failure> {
        Ok(self.by_pair(harness, session).cloned())
    }

    fn get(&self, id: &SessionId) -> Result<Option<SessionRecord>, Failure> {
        Ok(self.sessions.get(id).cloned())
    }

    fn rebind(
        &mut self,
        id: &SessionId,
        harness: &HarnessId,
        session: &str,
    ) -> Result<(), Failure> {
        // An id not kept is left alone, even onto a taken session: nothing would change.
        if !self.sessions.contains_key(id) {
            return Ok(());
        }
        if self
            .by_pair(harness, session)
            .is_some_and(|owner| owner != id)
        {
            return Err(Failure::Taken);
        }
        if let Some(record) = self.sessions.get_mut(id) {
            record.harness = harness.clone();
            session.clone_into(&mut record.harness_session);
            // The session it now stands for is new to its harness.
            record.kept = false;
        }
        Ok(())
    }

    fn keep(&mut self, id: &SessionId) -> Result<(), Failure> {
        if let Some(record) = self.sessions.get_mut(id) {
            record.kept = true;
        }
        Ok(())
    }

    fn remove(&mut self, id: &SessionId) -> Result<(), Failure> {
        self.sessions.remove(id);
        Ok(())
    }

    fn rename(&mut self, id: &SessionId, title: &str) -> Result<(), Failure> {
        if let Some(record) = self.sessions.get_mut(id) {
            record.title = Some(title.to_owned());
        }
        Ok(())
    }

    fn facts(&self, harness: &HarnessId) -> Result<HarnessFacts, Failure> {
        Ok(self.facts.get(harness).cloned().unwrap_or_default())
    }

    /// Key by key: what the change names replaces what was kept, the rest stays.
    fn save_facts(&mut self, harness: &HarnessId, change: &HarnessFacts) -> Result<(), Failure> {
        let kept = self.facts.entry(harness.clone()).or_default();
        if change.options.is_some() {
            kept.options.clone_from(&change.options);
        }
        if change.options_at.is_some() {
            kept.options_at.clone_from(&change.options_at);
        }
        if change.auth_methods.is_some() {
            kept.auth_methods.clone_from(&change.auth_methods);
        }
        Ok(())
    }
}
