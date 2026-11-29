//! Where the core's frames meet each connection's ACP version (D3): every frame a connection
//! delivers and every frame the core sends one passes its wire (`crate::versions`) here, the one
//! place each way. What a wire answers at once goes straight back to the connection; what it makes
//! for the core waits in [`Wires`] for the shell to take before its next mail. What a translation
//! could not carry is logged by name, never by content (S7).

use std::collections::{BTreeMap, VecDeque};

use localixd_acp1::Loss;
use localixd_contracts::frame::{ToClient, ToHarness};
use localixd_core::{ConnId, HarnessConn, Input, Level, Log};

use super::Adapters;
use crate::shell::Arrived;
use crate::versions::{ClientWire, HarnessWire};

/// Each open connection's wire, and the inputs made for the core in order.
#[derive(Debug, Default)]
pub(super) struct Wires {
    clients: BTreeMap<ConnId, ClientWire>,
    harnesses: BTreeMap<HarnessConn, HarnessWire>,
    made: VecDeque<Input>,
}

impl Wires {
    /// The next input made for the core.
    pub(super) fn made(&mut self) -> Option<Input> {
        self.made.pop_front()
    }

    /// A client connection closed: its wire is forgotten.
    pub(super) fn client_gone(&mut self, conn: ConnId) {
        self.clients.remove(&conn);
    }

    /// A harness process ended: its wire is forgotten.
    pub(super) fn harness_gone(&mut self, conn: HarnessConn) {
        self.harnesses.remove(&conn);
    }
}

impl Adapters {
    /// A frame a connection delivered, through its wire: the core's inputs kept, the answers its
    /// version gives at once sent back.
    pub(super) async fn take_frame(&mut self, frame: Arrived) {
        match frame {
            Arrived::Client(conn, frame) => {
                let step = self.wires.clients.entry(conn).or_default().arrived(frame);
                self.lost(&step.lost);
                let inputs = step.on.into_iter().map(|on| Input::from_client(conn, on));
                self.wires.made.extend(inputs);
                for back in step.back {
                    self.send_client(conn, back).await;
                }
            }
            Arrived::Harness(conn, frame) => {
                let step = self.wires.harnesses.entry(conn).or_default().arrived(frame);
                self.lost(&step.lost);
                let inputs = step.on.into_iter().map(|on| Input::from_harness(conn, on));
                self.wires.made.extend(inputs);
                for back in step.back {
                    self.send_harness(conn, back).await;
                }
            }
        }
    }

    /// A frame of the core's for a client, through its wire.
    pub(super) async fn carry_client(&mut self, conn: ConnId, frame: ToClient) {
        let step = self.wires.clients.entry(conn).or_default().sending(frame);
        self.lost(&step.lost);
        let inputs = step
            .back
            .into_iter()
            .map(|back| Input::from_client(conn, back));
        self.wires.made.extend(inputs);
        for on in step.on {
            self.send_client(conn, on).await;
        }
    }

    /// A frame of the core's for a harness, through its wire.
    pub(super) async fn carry_harness(&mut self, conn: HarnessConn, frame: ToHarness) {
        let step = self.wires.harnesses.entry(conn).or_default().sending(frame);
        self.lost(&step.lost);
        let inputs = step
            .back
            .into_iter()
            .map(|back| Input::from_harness(conn, back));
        self.wires.made.extend(inputs);
        for on in step.on {
            self.send_harness(conn, on).await;
        }
    }

    /// Sends a client a frame; a connection gone drops it, its close comes back as mail.
    async fn send_client(&self, conn: ConnId, frame: ToClient) {
        if let Some(outbox) = self.clients.get(&conn) {
            let _gone = outbox.send(frame).await;
        }
    }

    /// Sends a harness a frame; a process gone drops it, its end comes back as mail.
    async fn send_harness(&self, conn: HarnessConn, frame: ToHarness) {
        if let Some(harness) = self.harnesses.get(&conn) {
            let _gone = harness.outbox.send(frame).await;
        }
    }

    /// What a translation could not carry, at debug: a v1 peer gets less, by design.
    fn lost(&self, lost: &[Loss]) {
        for loss in lost {
            self.log
                .write(&Log::new(Level::Debug, "acp1.lost").with("what", loss));
        }
    }
}
