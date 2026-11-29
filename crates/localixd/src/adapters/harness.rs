//! What the shell says of a harness process that could not start or has ended: the core hears
//! each as the same `HarnessEvent`s, whatever the process's way out.

use localixd_core::{Ended, HarnessConn, HarnessEvent, Input, Level, Log};
use localixd_process::{Exit, Finished};

use super::Adapters;
use crate::shell::Mail;

impl Adapters {
    /// A harness that could not be started: the core hears it closed and ended, as for one that
    /// ended at once.
    pub(super) async fn not_started(&mut self, conn: HarnessConn, why: &str) {
        self.log
            .write(&Log::new(Level::Warn, "harness.not_started").with("error", why));
        for event in [
            HarnessEvent::Closed,
            HarnessEvent::Ended(Ended {
                code: None,
                signal: None,
                stopped: false,
            }),
        ] {
            drop(
                self.mailbox
                    .send(Mail::Input(Input::Harness(conn, event)))
                    .await,
            );
        }
    }
}

/// How a harness process ended, as the core hears it.
pub(super) fn ended_of(finished: &Finished) -> Ended {
    let (code, signal) = match finished.exit {
        Exit::Code(code) => (Some(code), None),
        Exit::Signal(signal) => (None, Some(signal)),
    };
    Ended {
        code,
        signal,
        stopped: finished.stopped,
    }
}
