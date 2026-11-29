//! Why a harness is not started, as a client is told it: its state (missing, unsupported), a run of
//! ends (the cooldown), the daemon ending, a start that failed. Each is ACP's error with the SDK's
//! wording (`Invalid params: …`, `Internal error: …`) and `data` naming the harness.

use localixd_contracts::acp::Error;
use localixd_contracts::ext::harnesses::HarnessStateKind;
use localixd_contracts::ids::HarnessId;
use localixd_contracts::time::Now;
use serde_json::json;

use super::{CRASH_COOLDOWN_MS, CRASH_WINDOW_MS, CRASHES, HarnessEntry, Pool};

/// The ACP versions the daemon speaks to a harness: v2, and v1 through the translator (D3). A
/// harness that answered in any other is `unsupported`.
pub(super) const SPOKEN: [u64; 2] = [1, 2];

/// `-32602` with the SDK's `invalidParams` wording.
fn invalid(why: &str, data: serde_json::Value) -> Error {
    Error::new(-32602, format!("Invalid params: {why}")).data(data)
}

/// `-32603` with the SDK's `internalError` wording.
fn internal(why: &str, data: serde_json::Value) -> Error {
    Error::new(-32603, format!("Internal error: {why}")).data(data)
}

/// No harness of that id.
pub(super) fn unknown(harness: &HarnessId) -> Error {
    invalid("no such harness", json!({ "harness": harness.as_str() }))
}

/// The daemon is ending: nothing starts.
pub(super) fn stopping(harness: &HarnessId) -> Error {
    internal(
        "localixd is stopping",
        json!({ "harness": harness.as_str() }),
    )
}

/// A start that failed, or a process that ended before it answered `initialize`.
pub(crate) fn did_not_start(entry: &HarnessEntry) -> Error {
    let id = entry.summary.id.as_str();
    internal(
        &format!(
            "{} did not start; `localixd harness check {id}` says why",
            entry.summary.name
        ),
        json!({ "harness": id }),
    )
}

/// Why the harness's state refuses a start, if it does.
pub(super) fn of_state(entry: &HarnessEntry) -> Option<Error> {
    let (id, name) = (entry.summary.id.as_str(), entry.summary.name.as_str());
    match entry.summary.state {
        HarnessStateKind::Ready | HarnessStateKind::Outdated => None,
        HarnessStateKind::Missing => {
            // By its name alone, as the harness list tells it (a path names the person's home),
            // with the line that installs it when the definition gives one.
            let command = entry.checked.command.as_deref().unwrap_or(id);
            let command = command.rsplit('/').next().unwrap_or(command);
            let install = entry.checked.install.as_deref();
            let how = install.map_or_else(String::new, |install| format!("; {install}"));
            Some(invalid(
                &format!("{name} needs {command}, which is not installed{how}"),
                json!({ "harness": id, "missing": command }),
            ))
        }
        HarnessStateKind::Unsupported => Some(invalid(
            &format!("{name} speaks an ACP version localixd does not; it speaks v1 and v2"),
            json!({ "harness": id, "supported": SPOKEN }),
        )),
    }
}

impl Pool {
    /// Why a new process of `harness` would not be started at `now`, if it would not: the daemon
    /// ending, no such harness, its state, a run of ends, nothing to start it with. The one
    /// decision a start makes, also asked by those that must not start one in vain (the index).
    #[must_use]
    pub fn refusal(&self, harness: &HarnessId, now: Now) -> Option<Error> {
        if self.shutting_down {
            return Some(stopping(harness));
        }
        let Some(entry) = self.entry(harness) else {
            return Some(unknown(harness));
        };
        of_state(entry)
            .or_else(|| self.cooling(entry, now))
            .or_else(|| entry.launch.is_none().then(|| did_not_start(entry)))
    }

    /// The ends of `harness` within the window before `now`.
    pub(super) fn recent(&self, harness: &HarnessId, now: Now) -> &[Now] {
        let ends = self.exits.get(harness).map_or(&[][..], Vec::as_slice);
        let kept = ends
            .iter()
            .position(|at| now.as_millis().saturating_sub(at.as_millis()) < CRASH_WINDOW_MS)
            .unwrap_or(ends.len());
        ends.get(kept..).unwrap_or_default()
    }

    /// Counts an end of `harness`'s process at `now`; ends older than the window are forgotten.
    pub(super) fn ended_at(&mut self, harness: &HarnessId, now: Now) {
        let kept = self.recent(harness, now).to_vec();
        let ends = self.exits.entry(harness.clone()).or_default();
        *ends = kept;
        ends.push(now);
    }

    /// Why `harness` is not started at `now` for ending too often, if it is not.
    pub(super) fn cooling(&self, entry: &HarnessEntry, now: Now) -> Option<Error> {
        let recent = self.recent(&entry.summary.id, now);
        let last = recent.last()?;
        if recent.len() < CRASHES {
            return None;
        }
        let since = now.as_millis().saturating_sub(last.as_millis());
        let wait = CRASH_COOLDOWN_MS
            .checked_sub(since)
            .filter(|wait| *wait > 0)?;
        let id = entry.summary.id.as_str();
        Some(internal(
            &format!(
                "{} stopped {} times in a minute; trying again in {} s",
                entry.summary.name,
                recent.len(),
                wait.div_ceil(1000)
            ),
            json!({ "harness": id, "retryInMs": wait }),
        ))
    }
}
