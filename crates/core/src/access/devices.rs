//! This machine's devices : `_ai.localix/devices/invite`, `list` and `revoke`, served by asking the
//! shell's keeper of `access.toml` and `devices.json` ([`DevicesAsk`]). The gate has already asked
//! `devices.manage` of an invite and a revoke (their rows); the rules past that are here: a device
//! that manages devices sees every row and any other its own alone, and a revoke is refused for a
//! device nobody lists, for `local`, and for the last `owner` (not counting `local`), so a browser
//! never locks every other one out of managing the machine.

use localixd_contracts::access::{Capability, Decision};
use localixd_contracts::acp::Error;
use localixd_contracts::ext::Bare;
use localixd_contracts::ext::devices::{
    DevicesInviteParams, DevicesInviteResult, DevicesListResult, DevicesRevokeParams,
    INVITE_PROFILE, OWNER_PROFILE,
};
use localixd_contracts::ids::DeviceId;
use serde_json::{Value, json};

use super::Access;
use crate::access::touches::{Touched, Touches};
use crate::io::{DevicesAnswer, DevicesAsk};
use crate::machine::{self, Caller};
use crate::route::{Family, Parsed, params};
use crate::world::Dest;
use crate::{Effect, Level, Log, World};

/// A client's request of devices.
#[derive(Debug, PartialEq)]
pub enum Call {
    /// `_ai.localix/devices/invite`.
    Invite(Box<DevicesInviteParams>),
    /// `_ai.localix/devices/list`.
    List,
    /// `_ai.localix/devices/revoke`.
    Revoke(DevicesRevokeParams),
}

impl Family for Call {
    fn parse(method: &str, given: Value) -> Parsed<Self> {
        match method {
            "_ai.localix/devices/invite" => {
                Parsed::Mine(params(given).map(|invite| Self::Invite(Box::new(invite))))
            }
            "_ai.localix/devices/list" => Parsed::Mine(params::<Bare>(given).map(|_| Self::List)),
            "_ai.localix/devices/revoke" => Parsed::Mine(params(given).map(Self::Revoke)),
            _ => Parsed::Other(given),
        }
    }

    fn method(&self) -> &'static str {
        match self {
            Self::Invite(_) => "_ai.localix/devices/invite",
            Self::List => "_ai.localix/devices/list",
            Self::Revoke(_) => "_ai.localix/devices/revoke",
        }
    }
}

/// Devices name nothing the gate reads: `devices.manage` is the device's, and which rows it
/// sees is decided here.
impl Touches for Call {
    fn touches(&self) -> Touched<'_> {
        match self {
            Self::Invite(_) | Self::List | Self::Revoke(_) => Touched::NOTHING,
        }
    }
}

/// What a devices call waits for from the keeper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// The invite held, for the caller; the profile it names, for the log.
    Invited {
        /// The caller.
        from: Caller,
        /// The device that gave it.
        by: DeviceId,
        /// Its profile, [`INVITE_PROFILE`] when it names none.
        profile: String,
    },
    /// The list, for the caller.
    Listed {
        /// The caller.
        from: Caller,
    },
    /// The list a revoke is checked against.
    Checked {
        /// The caller.
        from: Caller,
        /// The device to revoke.
        device: DeviceId,
        /// The device that revokes it.
        by: DeviceId,
    },
    /// The revoke itself.
    Revoked {
        /// The caller.
        from: Caller,
        /// The device revoked.
        device: DeviceId,
        /// The device that revoked it.
        by: DeviceId,
    },
}

impl Waiting {
    const fn caller(&self) -> Caller {
        match self {
            Self::Invited { from, .. }
            | Self::Listed { from }
            | Self::Checked { from, .. }
            | Self::Revoked { from, .. } => *from,
        }
    }
}

/// `-32602` in the SDK's words (`Invalid params: …`).
fn invalid(why: &str) -> Error {
    Error::new(-32602, format!("Invalid params: {why}")).data(json!({}))
}

/// `-32603` in the SDK's words (`Internal error: …`).
fn internal(why: &str) -> Error {
    Error::new(-32603, format!("Internal error: {why}")).data(json!({}))
}

/// Asks the keeper; its answer comes back as `Input::Devices`.
fn ask(world: &mut World, call: DevicesAsk, waiting: Waiting) {
    let waiting = machine::Waiting::Access(super::Waiting::Devices(waiting));
    let asked = world.ask(waiting, Dest::Machine);
    world.out.push(Effect::Devices(asked, call));
}

/// Whether a connection's grant manages devices now, unasked.
fn manages(world: &World, conn: crate::ConnId) -> bool {
    world
        .peers()
        .get(conn)
        .is_some_and(|peer| peer.grant().decisions.of(Capability::DevicesManage) == Decision::Allow)
}

impl Access {
    /// A devices call the gate let through: put to the keeper.
    pub(super) fn devices(world: &mut World, from: Caller, call: Call) {
        let Some(by) = world
            .peers()
            .get(from.conn)
            .map(|peer| peer.grant().device.clone())
        else {
            return;
        };
        match call {
            Call::Invite(invite) => {
                let profile = invite
                    .profile
                    .as_ref()
                    .map_or(INVITE_PROFILE, |profile| profile.as_str())
                    .to_owned();
                let waiting = Waiting::Invited {
                    from,
                    by: by.clone(),
                    profile,
                };
                ask(world, DevicesAsk::Invite { invite, by }, waiting);
            }
            Call::List => ask(world, DevicesAsk::List, Waiting::Listed { from }),
            Call::Revoke(revoke) => {
                let waiting = Waiting::Checked {
                    from,
                    device: revoke.device,
                    by,
                };
                ask(world, DevicesAsk::List, waiting);
            }
        }
    }

    /// The keeper's answer to what a devices call asked.
    pub(crate) fn devices_back(world: &mut World, waiting: Waiting, answer: DevicesAnswer) {
        let from = waiting.caller();
        let result = match (waiting, answer) {
            (_, DevicesAnswer::Refused(why)) => Err(invalid(&why)),
            (_, DevicesAnswer::Unavailable(why)) => Err(internal(&why)),
            (Waiting::Invited { by, profile, .. }, DevicesAnswer::Invited(until)) => {
                world.log(
                    Log::new(Level::Info, "access.invited")
                        .with("device", &by)
                        .with("profile", profile),
                );
                world.serialized(&DevicesInviteResult { until, meta: None })
            }
            (Waiting::Listed { from }, DevicesAnswer::Listed(list)) => {
                let list = seen_by(world, from, *list);
                world.serialized(&list)
            }
            (Waiting::Checked { from, device, by }, DevicesAnswer::Listed(list)) => {
                match revocable(&list, &device) {
                    Ok(()) => {
                        let call = DevicesAsk::Revoke {
                            device: device.clone(),
                            by: by.clone(),
                        };
                        ask(world, call, Waiting::Revoked { from, device, by });
                        return;
                    }
                    Err(error) => Err(error),
                }
            }
            (Waiting::Revoked { device, by, .. }, DevicesAnswer::Revoked) => {
                world.log(
                    Log::new(Level::Info, "access.revoked")
                        .with("device", &device)
                        .with("by", &by),
                );
                Ok(json!({}))
            }
            (
                Waiting::Invited { .. }
                | Waiting::Listed { .. }
                | Waiting::Checked { .. }
                | Waiting::Revoked { .. },
                DevicesAnswer::Invited(_) | DevicesAnswer::Listed(_) | DevicesAnswer::Revoked,
            ) => Err(internal("the devices' keeper answered another call")),
        };
        world.answer(from.conn, from.req, result);
    }

    /// A devices call answered with anything but the keeper's answer (a bug of the shell's):
    /// failed, so nothing waits on it for ever.
    pub(super) fn devices_failed(world: &mut World, waiting: &Waiting) {
        let from = waiting.caller();
        world.log(Log::new(Level::Warn, "access.devices_unexpected"));
        let error = internal("the devices' keeper did not answer");
        world.answer(from.conn, from.req, Err(error));
    }
}

/// The list as `from` may see it: every row to a device that manages devices, else its own.
fn seen_by(world: &World, from: Caller, mut list: DevicesListResult) -> DevicesListResult {
    if manages(world, from.conn) {
        return list;
    }
    let own = world
        .peers()
        .get(from.conn)
        .map(|peer| peer.grant().device.clone());
    list.devices.retain(|row| Some(&row.id) == own.as_ref());
    list
}

/// Whether `device` may be revoked by a browser: listed, not `local`, and not the last `owner`
/// but `local`.
fn revocable(list: &DevicesListResult, device: &DeviceId) -> Result<(), Error> {
    let Some(row) = list.devices.iter().find(|row| &row.id == device) else {
        return Err(invalid(&format!("no device {device}")));
    };
    let local = DeviceId::local();
    if device == &local {
        return Err(invalid("local is this machine: it cannot be revoked"));
    }
    let owners = list
        .devices
        .iter()
        .filter(|one| one.id != local && one.profile.as_str() == OWNER_PROFILE)
        .count();
    if row.profile.as_str() == OWNER_PROFILE && owners <= 1 {
        return Err(invalid(
            "the last owner stays: make another device an owner",
        ));
    }
    Ok(())
}
