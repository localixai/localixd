//! The process adapter, layer 2 (AGENTS.md R3): a program started from literal argv with exactly
//! the environment it is given (S3), at the head of its own process group, stopped as that
//! group (SIGTERM, then SIGKILL 3 s later) and killed with it should its owner go first, so
//! nothing it started outlives it. No `unsafe`: std's `process_group` and rustix's safe
//! `kill_process_group` (P5). Every wake is an event (an exit, output, a stop); the only timers
//! are one deadline a run and one grace a stop (E5), and the few short pauses of a start the
//! system says is busy (`spawn.rs`: a program written a moment before, Linux's ETXTBSY).
//!
//! - [`run`]: one bounded run (git, version probes, `ps`, `tar`): input written, the head of the
//!   output and the tail of the error output read, one deadline;
//! - [`launch`]: a long-lived child spoken to over stdio (a harness) and its [`Life`];
//! - [`stop_left_group`]: a group an earlier run left, stopped as the daemon's own are;
//! - [`detach`]: the one program meant to outlive its starter (`serve`, started by `acp`).
//!
//! No harness is named here (D1).

mod capture;
mod detach;
mod error;
mod group;
mod launch;
mod left;
mod program;
mod run;
mod signals;
mod spawn;

pub use detach::{Detached, FirstLine, detach};
pub use error::ProcessError;
pub use group::STOP_GRACE;
pub use launch::{Finished, Launch, Launched, Life, launch};
pub use left::stop_left_group;
pub use program::{Exit, Program};
pub use run::{Ended, Output, Run, run};
