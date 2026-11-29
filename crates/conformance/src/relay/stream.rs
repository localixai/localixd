//! A browser's end of one relayed stream, as the api's browser side holds it: binary frames out
//! (seen and tampered with on the way), the daemon's frames in, and how the stream closed.

use super::hub::{Command, StreamParts, ToHub};
use super::{Closed, Received, Seen, Tamper, Way};
use crate::Failure;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;

/// One browser stream through the relay.
pub struct StreamEnd {
    stream: usize,
    commands: SyncSender<Command>,
    from_daemon: Receiver<Received>,
    tamper: Option<Tamper>,
    sent: usize,
    hub: SyncSender<ToHub>,
    closed: Option<Closed>,
}

impl std::fmt::Debug for StreamEnd {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StreamEnd")
            .field("stream", &self.stream)
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

impl StreamEnd {
    pub(super) fn new(parts: StreamParts, hub: SyncSender<ToHub>) -> Self {
        Self {
            stream: parts.stream,
            commands: parts.commands,
            from_daemon: parts.from_daemon,
            tamper: parts.tamper,
            sent: 0,
            hub,
            closed: None,
        }
    }

    /// The stream's number on this relay, from 1 ([`super::Seen::stream`]).
    #[must_use]
    pub const fn number(&self) -> usize {
        self.stream
    }

    /// Sends one binary frame toward the daemon, through the tamper hook when one is set.
    pub fn send(&mut self, frame: &[u8]) {
        let _gone = self.hub.send(ToHub::Seen(Seen {
            stream: self.stream,
            way: Way::ToDaemon,
            frame: frame.to_vec(),
        }));
        let index = self.sent;
        self.sent += 1;
        let out = match &self.tamper {
            Some(tamper) => tamper(Way::ToDaemon, index, frame),
            None => vec![frame.to_vec()],
        };
        for frame in out {
            // A stream already closed takes nothing; its close is what `next` gives.
            let _gone = self.commands.send(Command::Binary(frame));
        }
    }

    /// The daemon's next frame, or how the stream closed (again on every later call).
    ///
    /// # Errors
    /// A [`Failure`] when neither came within `within`.
    pub fn next(&mut self, within: Duration) -> Result<Received, Failure> {
        if let Some(closed) = &self.closed {
            return Ok(Received::Closed(closed.clone()));
        }
        match self.from_daemon.recv_timeout(within) {
            Ok(Received::Closed(closed)) => {
                self.closed = Some(closed.clone());
                Ok(Received::Closed(closed))
            }
            Ok(frame) => Ok(frame),
            Err(RecvTimeoutError::Timeout) => Err(Failure(format!(
                "stream {}: nothing from the daemon in {within:?}",
                self.stream
            ))),
            Err(RecvTimeoutError::Disconnected) => {
                let closed = Closed {
                    code: 1006,
                    reason: String::new(),
                };
                self.closed = Some(closed.clone());
                Ok(Received::Closed(closed))
            }
        }
    }

    /// The browser leaves: the stream closes 1000.
    pub fn close(&mut self) {
        if self.closed.is_none() {
            let _gone = self
                .commands
                .send(Command::Close(1000, "the browser left".into()));
            self.closed = Some(Closed {
                code: 1000,
                reason: "the browser left".into(),
            });
        }
    }
}

impl Drop for StreamEnd {
    fn drop(&mut self) {
        self.close();
    }
}
