//! A child spoken to as ACP is spoken on stdio, one JSON message per line: its stdout read on a
//! thread of its own into a bounded channel, so every wait for a message is a wait on the channel
//! with one deadline, never a poll; and its end, by closing its stdin as a client ends `acp`, or
//! by a kill when it has not exited by a deadline.

use crate::Failure;
use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStdin, ChildStdout, Command};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

/// How many lines may wait unread before the reader waits too.
const UNREAD: usize = 4096;

/// The lines `stdout` writes, as they come; the channel closes when it ends.
///
/// # Errors
/// A [`Failure`] when the reader thread cannot start.
pub(crate) fn lines_of(stdout: ChildStdout) -> Result<Receiver<String>, Failure> {
    let (send, lines) = sync_channel(UNREAD);
    std::thread::Builder::new()
        .name("daemon-stdout".into())
        .spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if send.send(line).is_err() {
                    break;
                }
            }
        })
        .map_err(|error| Failure(format!("reader thread: {error}")))?;
    Ok(lines)
}

/// Ends `child` as a client ends `acp`: its stdin closed, then a wait of at most `within` for it
/// to exit, and a kill after. Whether it exited by itself.
pub(crate) fn stop(mut child: Child, stdin: Option<ChildStdin>, within: Duration) -> bool {
    drop(stdin);
    let pid = child.id();
    let (done, exited) = sync_channel(1);
    let spawned = std::thread::Builder::new()
        .name("wait".into())
        .spawn(move || {
            // A closed channel means the stop gave up waiting: nothing to tell.
            let _nobody_waits = done.send(child.wait().is_ok());
        });
    if spawned.is_ok() && exited.recv_timeout(within).is_ok() {
        return true;
    }
    if let Err(error) = Command::new("kill").args(["-9", &pid.to_string()]).status() {
        eprintln!("conformance: kill {pid}: {error}");
    }
    false
}
