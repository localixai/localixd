//! What the devices family asks of the shell's keeper of `access.toml` and `devices.json`
//! (`invite`, `devices`, `revoke`), and what it hears back. The rules (who sees which rows, what
//! may not be revoked) are the core's (`access/devices.rs`); the keeper only reads and writes the
//! files and holds the invites.

use localixd_contracts::ext::devices::{DevicesInviteParams, DevicesListResult};
use localixd_contracts::ids::DeviceId;
use localixd_contracts::time::Timestamp;

/// One call to the devices' keeper, answered by [`Input::Devices`](crate::Input::Devices).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicesAsk {
    /// Holds a browser invite given by `by` (`_ai.localix/devices/invite`); the keeper checks the
    /// profile against `access.toml` and refuses one it cannot grant.
    Invite {
        /// The invite.
        invite: Box<DevicesInviteParams>,
        /// The device that gave it.
        by: DeviceId,
    },
    /// Every device of this machine, `local` first, with the profiles an invite may name.
    List,
    /// Takes a device away: its tokens and keys, then its entry. The keeper reads the grants
    /// again and tells the core ([`Input::Grants`](crate::Input::Grants)) before it answers, so
    /// the device's connections are closed first.
    Revoke {
        /// The device revoked.
        device: DeviceId,
        /// The device that revoked it.
        by: DeviceId,
    },
}

/// The keeper's answer to a [`DevicesAsk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicesAnswer {
    /// The invite is held until this moment.
    Invited(Timestamp),
    /// The devices and profiles.
    Listed(Box<DevicesListResult>),
    /// The device is gone.
    Revoked,
    /// The caller's mistake (a profile `access.toml` does not know): `-32602` with these words.
    Refused(String),
    /// The keeper cannot do it (none runs, a file did not read or write): `-32603` with these
    /// words.
    Unavailable(String),
}
