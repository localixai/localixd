//! The port this adapter serves, whole: every call the daemon makes of its store. It is
//! `localixd_contracts::store::Store` in the tests' own terms (the facts type and the failure
//! here), so the contract suite runs every call on the fake as on SQLite. `close` is the store's
//! drop.

use localixd_contracts::acp::{AuthMethod, SessionConfigOption};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::{SessionKey, SessionRecord};
use localixd_store::{Error, SqliteStore};
use serde::{Deserialize, Serialize};

/// What the daemon last learned about a harness, every key optional and
/// left out when unknown, so a change names only what it sets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HarnessFacts {
    /// The harness's session options (models, modes), as it last reported them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) options: Option<Vec<SessionConfigOption>>,
    /// The version of the harness's command when `options` were learned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) options_at: Option<String>,
    /// How the harness signs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) auth_methods: Option<Vec<AuthMethod>>,
}

/// What a call of the port fails with, as the proposed `StoreError` names it (beside `Version`,
/// which only opening returns).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The harness session is already another id's (`rebind`).
    Taken,
    /// Anything the backend refused.
    Backend(String),
}

/// The port, as proposed for `localixd_contracts::store::Store`.
pub(crate) trait FullStore {
    fn id_for(
        &mut self,
        harness: &HarnessId,
        harness_session: &str,
        cwd: &str,
    ) -> Result<SessionId, Failure>;
    fn records(&mut self, keys: &[SessionKey]) -> Result<Vec<SessionRecord>, Failure>;
    fn find(
        &self,
        harness: &HarnessId,
        harness_session: &str,
    ) -> Result<Option<SessionId>, Failure>;
    fn get(&self, id: &SessionId) -> Result<Option<SessionRecord>, Failure>;
    fn rebind(
        &mut self,
        id: &SessionId,
        harness: &HarnessId,
        harness_session: &str,
    ) -> Result<(), Failure>;
    fn keep(&mut self, id: &SessionId) -> Result<(), Failure>;
    fn remove(&mut self, id: &SessionId) -> Result<(), Failure>;
    fn rename(&mut self, id: &SessionId, title: &str) -> Result<(), Failure>;
    fn facts(&self, harness: &HarnessId) -> Result<HarnessFacts, Failure>;
    fn save_facts(&mut self, harness: &HarnessId, change: &HarnessFacts) -> Result<(), Failure>;
}

fn failure(error: Error) -> Failure {
    match error {
        Error::Taken => Failure::Taken,
        other @ (Error::Version { .. }
        | Error::Private { .. }
        | Error::Facts(_)
        | Error::FactsShape
        | Error::Sqlite { .. }) => Failure::Backend(other.to_string()),
    }
}

impl FullStore for SqliteStore {
    fn id_for(
        &mut self,
        harness: &HarnessId,
        session: &str,
        cwd: &str,
    ) -> Result<SessionId, Failure> {
        Self::id_for(self, harness, session, cwd).map_err(failure)
    }
    fn records(&mut self, keys: &[SessionKey]) -> Result<Vec<SessionRecord>, Failure> {
        Self::records(self, keys).map_err(failure)
    }
    fn find(&self, harness: &HarnessId, session: &str) -> Result<Option<SessionId>, Failure> {
        Self::find(self, harness, session).map_err(failure)
    }
    fn get(&self, id: &SessionId) -> Result<Option<SessionRecord>, Failure> {
        Self::get(self, id).map_err(failure)
    }
    fn rebind(
        &mut self,
        id: &SessionId,
        harness: &HarnessId,
        session: &str,
    ) -> Result<(), Failure> {
        Self::rebind(self, id, harness, session).map_err(failure)
    }
    fn keep(&mut self, id: &SessionId) -> Result<(), Failure> {
        Self::keep(self, id).map_err(failure)
    }
    fn remove(&mut self, id: &SessionId) -> Result<(), Failure> {
        Self::remove(self, id).map_err(failure)
    }
    fn rename(&mut self, id: &SessionId, title: &str) -> Result<(), Failure> {
        Self::rename(self, id, title).map_err(failure)
    }
    fn facts(&self, harness: &HarnessId) -> Result<HarnessFacts, Failure> {
        Self::facts(self, harness).map_err(failure)
    }
    fn save_facts(&mut self, harness: &HarnessId, change: &HarnessFacts) -> Result<(), Failure> {
        Self::save_facts(self, harness, change).map_err(failure)
    }
}

/// A harness id the test names; valid by construction.
pub(crate) fn harness(name: &str) -> HarnessId {
    HarnessId::try_from(name.to_owned()).unwrap()
}

/// A key the test names.
pub(crate) fn key(name: &str, harness_session: &str, cwd: &str) -> SessionKey {
    SessionKey {
        harness: harness(name),
        harness_session: harness_session.to_owned(),
        cwd: cwd.to_owned(),
    }
}
