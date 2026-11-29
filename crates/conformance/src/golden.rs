//! Recorded traces, one file per case in `tests/<suite>/traces/<case>.jsonl`: the contract. They
//! were recorded from the Bun daemon, the reference until the cutover, and are rewritten only
//! for an intended change of the contract: `LOCALIXD_CONFORMANCE_RECORD=1` writes the run's trace
//! instead of comparing it, in the change that says why. A run that differs is fixed in the
//! daemon or the fake agent, never by recording.

use crate::{Failure, Outcome};
use std::path::{Path, PathBuf};

/// Where a case's recorded trace lives, under the tests folder `root` names.
#[must_use]
pub fn path(root: &Path, case: &str) -> PathBuf {
    root.join("traces").join(format!("{case}.jsonl"))
}

/// Whether this run records instead of comparing (`LOCALIXD_CONFORMANCE_RECORD`).
#[must_use]
pub fn recording() -> bool {
    std::env::var_os("LOCALIXD_CONFORMANCE_RECORD").is_some()
}

/// Compares a run's trace with the recording; records it instead when asked.
///
/// # Errors
/// A [`Failure`] naming the first line that differs, that no trace is recorded yet, or that a
/// recording could not be written.
pub fn check(root: &Path, case: &str, lines: &str) -> Outcome {
    let file = path(root, case);
    if recording() {
        let written = std::fs::create_dir_all(file.parent().unwrap_or(root))
            .and_then(|()| std::fs::write(&file, lines));
        return written.map_err(|error| Failure(format!("{}: {error}", file.display())));
    }
    let Ok(recorded) = std::fs::read_to_string(&file) else {
        return Err(Failure(format!(
            "{case}: no trace at {}; record one with LOCALIXD_CONFORMANCE_RECORD=1 only for an \
             intended change of the contract",
            file.display()
        )));
    };
    for (at, (want, got)) in recorded.lines().zip(lines.lines()).enumerate() {
        if want != got {
            return Err(Failure(format!(
                "{case}: message {at} differs\n  recorded: {want}\n  this run: {got}"
            )));
        }
    }
    let (want, got) = (recorded.lines().count(), lines.lines().count());
    if want == got {
        Ok(())
    } else {
        Err(Failure(format!(
            "{case}: {got} messages where {want} were recorded"
        )))
    }
}
