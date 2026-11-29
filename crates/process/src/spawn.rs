//! Starting a child, tried again while the system says its program is busy (ETXTBSY).
//!
//! Why a program just written can be busy: on Linux, while one thread holds a new program open
//! for writing (an install downloading a build), any process another thread starts in that moment
//! gets a copy of the descriptor, and keeps it until its own exec closes it (`O_CLOEXEC` closes it
//! at the exec, not at the fork). An exec of a file some process holds open for writing fails
//! with ETXTBSY, so the program is busy for as long as that child takes between its fork and its
//! exec: microseconds, and never longer than one exec. The daemon starts processes from many
//! tasks (harnesses, git, probes), so a harness installed and started at once can meet the
//! window. Closing it for good would take one lock held across every write of an executable and
//! every start in the daemon, across the `fs`, `http` and `process` adapters (P2, R3 refuse it).
//!
//! Why this is not polling (E5): it is one syscall that failed for a transient kernel reason,
//! retried at the use that needs it, a fixed small number of times with growing pauses
//! ([`BUSY_PAUSES`], 200 ms in all), only for that error; anything else, and the last busy, is
//! the answer. Nothing is asked on a period, and nothing waits once the start is decided.

use std::io;
use std::time::Duration;

use tokio::process::{Child, Command};

use crate::error::ProcessError;

/// The pauses before each try after a busy one: four tries, 200 ms of pauses at most.
const BUSY_PAUSES: [Duration; 3] = [
    Duration::from_millis(10),
    Duration::from_millis(40),
    Duration::from_millis(150),
];

/// A started child and how many of its tries found its program busy (0 nearly always).
pub(crate) struct Spawned {
    pub(crate) child: Child,
    pub(crate) busy: u32,
}

/// Starts `command`, trying again after each pause of [`BUSY_PAUSES`] while it fails with
/// ETXTBSY.
///
/// # Errors
/// [`ProcessError::Start`] with the system's error: any but ETXTBSY at once, ETXTBSY once the
/// pauses are spent.
pub(crate) async fn spawn(command: &mut Command, program: &str) -> Result<Spawned, ProcessError> {
    let mut pauses = BUSY_PAUSES.iter();
    let mut busy = 0_u32;
    loop {
        match command.spawn() {
            Ok(child) => return Ok(Spawned { child, busy }),
            Err(source) if source.kind() == io::ErrorKind::ExecutableFileBusy => {
                let Some(pause) = pauses.next() else {
                    return Err(start(program, source));
                };
                busy = busy.saturating_add(1);
                tokio::time::sleep(*pause).await;
            }
            Err(source) => return Err(start(program, source)),
        }
    }
}

fn start(program: &str, source: io::Error) -> ProcessError {
    ProcessError::Start {
        program: program.to_owned(),
        source,
    }
}
