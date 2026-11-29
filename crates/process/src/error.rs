//! How running a process fails (err-thiserror-lib): it did not start, or its pipes or its wait
//! failed. How it ended (a code, a signal, its deadline) is not an error: it is the answer.

use std::io;

/// Why a process gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    /// It could not be started: no such program, not allowed, no folder.
    #[error("{program} could not start")]
    Start {
        /// The program, as named.
        program: String,
        /// What the system said.
        #[source]
        source: io::Error,
    },
    /// It started but has no process id to stop its group by (it was already reaped).
    #[error("{program} started without a process id")]
    NoId {
        /// The program, as named.
        program: String,
    },
    /// Reading its output failed.
    #[error("reading the output of {program} failed")]
    Read {
        /// The program, as named.
        program: String,
        /// What the system said.
        #[source]
        source: io::Error,
    },
    /// Waiting for it to end failed.
    #[error("waiting for {program} failed")]
    Wait {
        /// The program, as named.
        program: String,
        /// What the system said.
        #[source]
        source: io::Error,
    },
}
