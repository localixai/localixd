//! A harness whose list cannot be read (map LXD-002). A first read that fails ends a client's wait
//! as a whole read does: the harness leaves `pending` and each listener is told why in
//! `_ai.localix/sessions/pending`'s `failed`; the read is asked again by the next list or event
//! that wants it, never on a clock (E5). A harness that cannot run is never started for a read
//! and is never pending: one the pool would refuse (missing, unsupported, cooling, the daemon
//! ending) and one that did not start, while it is launched the same way and has not run since.
//! Nor is one whose `session/list` was answered `-32601`, while it is launched the same way: it
//! has no list (v2 makes the method baseline, so only a v1 harness without
//! `sessionCapabilities.list`, answered so by the translator, D3), and asking it on every list
//! would name it pending each time.

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::acp::Error;
use localixd_contracts::ext::sessions::SessionsReadFailure;
use localixd_contracts::ids::HarnessId;
use localixd_contracts::wire::SafeInt;

use super::Index;
use super::tell::{listed, may_list};
use crate::World;

/// The code a read the daemon itself ended is told with: JSON-RPC's internal error.
const INTERNAL: i32 = -32603;

/// The code of a read answered by a harness that has no `session/list`: JSON-RPC's method not
/// found (ACP v2 "Errors": a method not implemented, or capability-gated and not advertised).
pub(crate) const METHOD_NOT_FOUND: i32 = -32601;

/// A harness no read asks while it is launched by `argv`, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stuck {
    argv: Vec<String>,
    why: StuckWhy,
}

/// Why no read asks a harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StuckWhy {
    /// It did not start; it may be read again once it runs.
    NotStarted,
    /// It has no `session/list`; a new process of the same launch has none either.
    NoList,
}

/// Why a read ended in failure: as the client is told it, and as the log keeps it.
#[derive(Debug, Clone)]
pub(crate) struct Failure {
    /// What the client is told.
    pub(crate) told: SessionsReadFailure,
    /// What the log says, which may say more than the client is told (the store's own words).
    pub(crate) why: String,
}

impl Failure {
    /// The error a harness, or the pool on its behalf, answered the read with.
    /// Its `data`, when a sentence (`"the harness is gone"`), is said after its message.
    pub(crate) fn of_error(harness: &HarnessId, error: &Error) -> Self {
        let message = match error.data.as_ref().and_then(serde_json::Value::as_str) {
            Some(data) => format!("{}: {data}", error.message),
            None => error.message.clone(),
        };
        Self {
            told: told(harness, i32::from(error.code), &message),
            why: message,
        }
    }

    /// A read the daemon ended itself: `message` for the client, `why` for the log.
    pub(crate) fn internal(harness: &HarnessId, message: &str, why: String) -> Self {
        Self {
            told: told(harness, INTERNAL, &format!("Internal error: {message}")),
            why,
        }
    }
}

fn told(harness: &HarnessId, code: i32, message: &str) -> SessionsReadFailure {
    SessionsReadFailure {
        harness: harness.clone(),
        code: SafeInt::from(code),
        message: message.to_owned(),
    }
}

impl Index {
    /// Whether a read may ask `harness` now: it runs, or the pool would start it, and it did not
    /// fail to start as it is launched now.
    pub(crate) fn runs(&self, world: &World, harness: &HarnessId) -> bool {
        let pool = world.pool();
        let argv = pool
            .entry(harness)
            .and_then(|entry| entry.launch.as_ref())
            .map(|launch| &launch.argv);
        let stuck = self
            .stuck
            .get(harness)
            .is_some_and(|stuck| Some(&stuck.argv) == argv);
        !stuck && (pool.running(harness).is_some() || pool.refusal(harness, world.now()).is_none())
    }

    /// Of the harnesses a device's list covers, those a read may ask now.
    pub(crate) fn readable(&self, world: &World, grant: &DeviceGrant) -> Vec<HarnessId> {
        listed(world, grant)
            .into_iter()
            .filter(|harness| self.runs(world, harness))
            .collect()
    }

    /// The harness did not start (`harnesses::Event::NotStarted`): no read starts it again while
    /// it is launched the same way, until it runs for something else.
    pub(crate) fn not_started(&mut self, world: &World, harness: &HarnessId) {
        self.stick(world, harness, StuckWhy::NotStarted);
    }

    /// The harness answered a read `-32601`: no read asks it again while it is launched the same
    /// way.
    pub(crate) fn no_list(&mut self, world: &World, harness: &HarnessId) {
        self.stick(world, harness, StuckWhy::NoList);
    }

    fn stick(&mut self, world: &World, harness: &HarnessId, why: StuckWhy) {
        let argv = world
            .pool()
            .entry(harness)
            .and_then(|entry| entry.launch.as_ref())
            .map(|launch| launch.argv.clone());
        if let Some(argv) = argv {
            self.stuck.insert(harness.clone(), Stuck { argv, why });
        }
    }

    /// The harness answered `initialize` (`harnesses::Event::Ready`): it runs, and may be read,
    /// unless it has no list.
    pub(crate) fn started(&mut self, harness: &HarnessId) {
        if self
            .stuck
            .get(harness)
            .is_some_and(|stuck| stuck.why == StuckWhy::NotStarted)
        {
            self.stuck.remove(harness);
        }
    }

    /// The harnesses a device may list whose first read failed, and why; none once read whole.
    pub(crate) fn failed_of(&self, grant: &DeviceGrant) -> Vec<SessionsReadFailure> {
        self.reads
            .iter()
            .filter(|(harness, _)| {
                may_list(grant, None, harness)
                    && grant
                        .harnesses
                        .as_ref()
                        .is_none_or(|only| only.contains(harness))
            })
            .filter_map(|(_, reading)| reading.failure.clone())
            .collect()
    }
}
