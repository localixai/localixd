//! What a revocation tells the connections it closes: each one with a word is told first, so it
//! closes `4403`; a listener's (the socket, the TCP port) are counted by device and said in
//! `access.log` once per device when the core has settled, `<n> connection(s) closed` (a link
//! stream says its own).

use std::collections::BTreeMap;

use localixd_contracts::ids::DeviceId;
use localixd_core::ConnId;
use tokio::sync::oneshot;

use crate::access_log::AccessEvent;
use crate::log::Logger;

/// The connections a revocation may close, and those it closed since the last settle.
#[derive(Debug, Default)]
pub(super) struct Revocations {
    /// What tells a connection its close is a revocation (`Accepted::revoke`).
    words: BTreeMap<ConnId, oneshot::Sender<()>>,
    /// The device of each listener's connection (`Accepted::listener`).
    listened: BTreeMap<ConnId, DeviceId>,
    /// The listener's connections closed since the core last settled, by device.
    closed: BTreeMap<DeviceId, usize>,
}

impl Revocations {
    /// A connection opened: its word, and its device when a listener took it.
    pub(super) fn opened(
        &mut self,
        conn: ConnId,
        word: Option<oneshot::Sender<()>>,
        listener: Option<DeviceId>,
    ) {
        if let Some(word) = word {
            self.words.insert(conn, word);
        }
        if let Some(device) = listener {
            self.listened.insert(conn, device);
        }
    }

    /// The core closes `conn` for its device's revocation: told, and counted.
    pub(super) fn revoke(&mut self, conn: ConnId) {
        if let Some(word) = self.words.remove(&conn) {
            let _gone = word.send(());
        }
        if let Some(device) = self.listened.remove(&conn) {
            *self.closed.entry(device).or_default() += 1;
        }
    }

    /// `conn` closed on its own: nothing to tell it.
    pub(super) fn gone(&mut self, conn: ConnId) {
        self.words.remove(&conn);
        self.listened.remove(&conn);
    }

    /// What was closed since the last settle, said once per device.
    pub(super) fn settle(&mut self, log: Logger) {
        for (device, closed) in std::mem::take(&mut self.closed) {
            log.access(&AccessEvent::Revoked {
                device: device.to_string(),
                reason: format!("{closed} connection(s) closed"),
            });
        }
    }
}
