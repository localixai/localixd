//! The link out to the service, as `serve` keeps it: one task, the keeper ([`keeper`]), owns the
//! pure link machine (`localixd-link`), the invites a browser pairs under (`crate::invites`), and
//! what access says of every browser key (`crate::devices::AccessView`). It arms one timer, for the
//! moment the machine names (E5, P2), and carries out the machine's effects with the WSS transport
//! (`localixd-transport`): the link's own socket ([`control`]) and each stream's ([`stream`]),
//! where the browser's handshake is answered (`localixd_e2e::respond`) and the sealed ACP becomes a
//! client connection of the device the browser's key is ([`sealed`]), with that device's grant: the
//! core's access decides every call of it as of any other connection.
//!
//! `daemon.toml` and `link.token` are read again when the folder's watch says they changed
//! (`crate::watch`), so `localixd link` and `unlink` reach a running daemon with no restart; a
//! `link.invite` left by a `localixd link` that found no `serve` is taken up as it appears; how
//! the link fares is written to `link.status.json` (never the credential), only from what
//! happened to the link.

mod asks;
mod control;
mod effects;
pub(crate) mod files;
mod keeper;
mod sealed;
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::wildcard_enum_match_arm,
    reason = "test code: a broken run is the test's failure"
)]
mod sim;
mod stream;
mod wire;

use localixd_contracts::access::DeviceGrant;
use localixd_link::{Control, DialId, StreamEvent, StreamKey};
use tokio::sync::{mpsc, oneshot};

use crate::devices::{AccessView, KeyRefusal};
use crate::invites::HeldInvite;

pub use keeper::{Setup, start};

/// The link as `serve` keeps it: access read as it is now, the keeper started on it, and the
/// devices' keeper the core's `_ai.localix/devices/*` reach, holding invites through the
/// keeper's desk.
///
/// # Errors
/// What is wrong with `access.toml`, `devices.json`, `daemon.toml` or `link.token`, said whole.
pub async fn serve(
    home: &std::path::Path,
    env: &std::collections::BTreeMap<String, String>,
    log: crate::log::Logger,
    mailbox: crate::adapters::Mailbox,
    seed: u64,
) -> Result<(LinkHandle, crate::devices::DevicesKeeper), String> {
    let (folder, environment) = (home.to_path_buf(), env.clone());
    let view = keeper::blocking(move || {
        crate::devices::read_view(&folder, &environment).map_err(|error| error.to_string())
    })
    .await?;
    let setup = Setup {
        home: home.to_path_buf(),
        env: env.clone(),
        log,
        mailbox,
        view,
        seed,
    };
    // The keeper runs until it is told to stop; nothing waits for its task.
    let (link, desk, _running) = start(setup).await?;
    let keeper = crate::devices::DevicesKeeper {
        home: home.to_path_buf(),
        env: env.clone(),
        desk: Some(desk),
    };
    Ok((link, keeper))
}

/// How many messages wait for the keeper before their sender waits (S6).
const QUEUE: usize = 256;

/// What the keeper is told.
#[derive(Debug)]
pub(crate) enum KeeperMail {
    /// `daemon.toml` or `link.token` may have changed: read them again.
    Files,
    /// `link.invite` may have appeared: take it up.
    InviteFile,
    /// What access says now (`access.toml`, `devices.json` read again).
    View(Box<AccessView>),
    /// Something on one dial of the link's own socket.
    Control {
        /// The link it belongs to (a link replaced is a new generation).
        generation: u64,
        /// The dial.
        dial: DialId,
        /// What happened.
        event: Control,
    },
    /// Something on one stream socket.
    Stream {
        /// The link it belongs to.
        generation: u64,
        /// The stream.
        key: StreamKey,
        /// What happened.
        event: StreamEvent,
    },
    /// A stream's handshake asks what only the keeper knows.
    Ask(Ask),
    /// A paired browser's files are written (or could not be): its grant is read back.
    Enrolled {
        /// What access says now and the device, or why the files could not be written.
        result: Result<(Box<AccessView>, localixd_contracts::ids::DeviceId), String>,
        /// Where the stream waits for its grant.
        reply: oneshot::Sender<Result<DeviceGrant, String>>,
    },
    /// The daemon is ending.
    Stop,
}

/// What a stream's handshake asks the keeper.
#[derive(Debug)]
pub(crate) enum Ask {
    /// Which device a browser's key is, and whether it may connect now.
    Identify {
        /// The browser's static public key.
        key: [u8; 32],
        /// The device's grant, or why it is refused.
        reply: oneshot::Sender<Result<DeviceGrant, KeyRefusal>>,
    },
    /// The invite of a nameplate, taken once.
    Invite {
        /// The nameplate, 32 lower-case hex characters.
        nameplate: String,
        /// The invite, if one is held and has not run out.
        reply: oneshot::Sender<Option<HeldInvite>>,
    },
    /// Make a paired browser a device of its invite's profile.
    Enrol {
        /// The browser's static public key.
        key: [u8; 32],
        /// The name it gave itself.
        name: String,
        /// The invite it paired under.
        invite: HeldInvite,
        /// The new device's grant, or why it could not be made.
        reply: oneshot::Sender<Result<DeviceGrant, String>>,
    },
}

/// The keeper's address, for the folder's watch and the daemon's end.
#[derive(Debug, Clone)]
pub struct LinkHandle(mpsc::Sender<KeeperMail>);

impl LinkHandle {
    /// `daemon.toml` or `link.token` may have changed.
    pub async fn files(&self) {
        drop(self.0.send(KeeperMail::Files).await);
    }

    /// `link.invite` may have appeared.
    pub async fn invite_file(&self) {
        drop(self.0.send(KeeperMail::InviteFile).await);
    }

    /// What access says now; told before the core hears the same change, so a stream whose
    /// handshake ends after it is decided by it.
    pub async fn view(&self, view: AccessView) {
        drop(self.0.send(KeeperMail::View(Box::new(view))).await);
    }

    /// Stops dialling and closes the link and its streams.
    pub async fn stop(&self) {
        drop(self.0.send(KeeperMail::Stop).await);
    }
}
