//! The port as `contracts` defines it (`localixd_contracts::store::Store`), over the store's own
//! calls: each call is the inherent one, its error put in the port's terms by the `From` below.

use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::{HarnessFacts, SessionKey, SessionRecord, Store, StoreError};

use crate::{Error, SqliteStore};

/// The store's error in the port's terms: `Taken` and the version stay typed (a version that is
/// no `u32` stays the backend's, with its number in the message), everything else is the
/// backend's failure with its whole cause as the source.
impl From<Error> for StoreError {
    fn from(error: Error) -> Self {
        match error {
            Error::Taken => Self::Taken,
            Error::Version {
                found, expected, ..
            } if u32::try_from(found).is_ok() => Self::Version {
                found: u32::try_from(found).unwrap_or_default(),
                expected,
            },
            other @ (Error::Version { .. }
            | Error::Private { .. }
            | Error::Facts(_)
            | Error::FactsShape
            | Error::Sqlite { .. }) => Self::Backend(Box::new(other)),
        }
    }
}

impl Store for SqliteStore {
    fn id_for(
        &mut self,
        harness: &HarnessId,
        harness_session: &str,
        cwd: &str,
    ) -> Result<SessionId, StoreError> {
        Self::id_for(self, harness, harness_session, cwd).map_err(StoreError::from)
    }

    fn records(&mut self, keys: &[SessionKey]) -> Result<Vec<SessionRecord>, StoreError> {
        Self::records(self, keys).map_err(StoreError::from)
    }

    fn get(&self, id: &SessionId) -> Result<Option<SessionRecord>, StoreError> {
        Self::get(self, id).map_err(StoreError::from)
    }

    fn find(
        &self,
        harness: &HarnessId,
        harness_session: &str,
    ) -> Result<Option<SessionId>, StoreError> {
        Self::find(self, harness, harness_session).map_err(StoreError::from)
    }

    fn rebind(
        &mut self,
        id: &SessionId,
        harness: &HarnessId,
        harness_session: &str,
    ) -> Result<(), StoreError> {
        Self::rebind(self, id, harness, harness_session).map_err(StoreError::from)
    }

    fn keep(&mut self, id: &SessionId) -> Result<(), StoreError> {
        Self::keep(self, id).map_err(StoreError::from)
    }

    fn remove(&mut self, id: &SessionId) -> Result<(), StoreError> {
        Self::remove(self, id).map_err(StoreError::from)
    }

    fn rename(&mut self, id: &SessionId, title: &str) -> Result<(), StoreError> {
        Self::rename(self, id, title).map_err(StoreError::from)
    }

    fn facts(&self, harness: &HarnessId) -> Result<HarnessFacts, StoreError> {
        Self::facts(self, harness).map_err(StoreError::from)
    }

    fn save_facts(&mut self, harness: &HarnessId, change: &HarnessFacts) -> Result<(), StoreError> {
        Self::save_facts(self, harness, change).map_err(StoreError::from)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn the_port_keeps_taken_and_the_version_typed_and_the_cause_as_the_source() {
        let version = Error::Version {
            path: PathBuf::from("/h/daemon.db"),
            found: 5,
            expected: 4,
        };
        assert!(matches!(
            StoreError::from(version),
            StoreError::Version {
                found: 5,
                expected: 4
            }
        ));
        assert!(matches!(StoreError::from(Error::Taken), StoreError::Taken));
        let private = Error::Private {
            path: PathBuf::from("/h/daemon.db"),
            source: std::io::Error::other("denied"),
        };
        let StoreError::Backend(source) = StoreError::from(private) else {
            panic!("not a backend error");
        };
        assert_eq!(
            source.to_string(),
            "cannot make /h/daemon.db readable by its owner alone"
        );
        assert_eq!(
            source.source().map(ToString::to_string).as_deref(),
            Some("denied")
        );
    }

    #[test]
    fn a_negative_version_is_the_backends_with_its_number() {
        let error = Error::Version {
            path: PathBuf::from("/h/daemon.db"),
            found: -1,
            expected: 4,
        };
        let StoreError::Backend(source) = StoreError::from(error) else {
            panic!("not a backend error");
        };
        assert!(
            source.to_string().contains("has store version -1"),
            "{source}"
        );
    }
}
