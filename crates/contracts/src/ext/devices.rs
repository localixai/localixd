//! Devices: a one-time invite for one more browser.

use serde::{Deserialize, Serialize};

use crate::ids::{DeviceId, ProfileName};
use crate::time::{Date, Timestamp};
use crate::wire::{Meta, NonEmpty, chars_within, present, text};

/// How long an invite may be taken after it is given, in milliseconds: the code's whole life.
pub const INVITE_MS: u64 = 10 * 60_000;
/// The profile an invited browser gets when the inviter names none.
pub const INVITE_PROFILE: &str = "chat";
/// The profile whose last device may not be revoked by another device.
pub const OWNER_PROFILE: &str = "owner";

/// `count` bytes as lower-case hex.
fn hex(text: &str, count: usize) -> Option<&str> {
    let digit = |byte: &u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte);
    (text.len() == count * 2 && text.as_bytes().iter().all(digit)).then_some(text)
}

text!(
    /// 16 bytes as 32 lower-case hex characters: a pairing's nameplate.
    NameplateHex,
    "16 bytes in lower-case hex",
    |text| hex(text, 16)
);

text!(
    /// 32 bytes as 64 lower-case hex characters: a pairing's pre-shared key.
    PskHex,
    "32 bytes in lower-case hex",
    |text| hex(text, 32)
);

fn device_name(text: &str) -> Option<&str> {
    let kept = text.trim();
    chars_within(kept, 1, 60).then_some(kept)
}

text!(
    /// What to call a device: trimmed, 1 to 60 characters.
    DeviceName,
    "a device name",
    device_name
);

/// `_ai.localix/devices/invite`'s params: the nameplate and pre-shared key of a pairing code the
/// caller made. The browser that pairs with it within [`INVITE_MS`] becomes a device of
/// `profile`; held in the running daemon's memory only, taken by the first pairing that names
/// its nameplate, whether it succeeds or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct DevicesInviteParams {
    /// The code's nameplate.
    pub nameplate: NameplateHex,
    /// The code's pre-shared key.
    pub psk: PskHex,
    /// The new device's profile; [`INVITE_PROFILE`] when none is named.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub profile: Option<ProfileName>,
    /// What to call it; else the name the browser gives itself as it pairs.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub name: Option<DeviceName>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/devices/invite`'s result: when the invite runs out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct DevicesInviteResult {
    /// When.
    pub until: Timestamp,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

fn row_name(text: &str) -> Option<&str> {
    chars_within(text, 1, 80).then_some(text)
}

text!(
    /// What a device is called in its row: 1 to 80 characters.
    RowName,
    "a device's name",
    row_name
);

/// One device of this machine as `_ai.localix/devices/list` answers it, what `localixd devices
/// list` shows: no token, no key, only what a person compares and decides by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct DeviceRow {
    /// Its id.
    pub id: DeviceId,
    /// What it is called.
    pub name: RowName,
    /// Its profile.
    pub profile: NonEmpty,
    /// A browser's key fingerprint, as that browser shows it; none for a program.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub fingerprint: Option<String>,
    /// When its first token or key was paired; none for `local` and a device with neither.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub created: Option<Timestamp>,
    /// Its last connection in `access.log`, when the log still holds one.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub last_seen: Option<Timestamp>,
    /// The last day it may connect (`access.toml`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub expires: Option<Date>,
}

/// `_ai.localix/devices/list`'s result: the devices, and the profiles an invite may name
/// (built-in ones first, then the person's).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct DevicesListResult {
    /// The devices: every one to a manager, its own row alone to any other device.
    pub devices: Vec<DeviceRow>,
    /// The profiles.
    pub profiles: Vec<NonEmpty>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/devices/revoke`'s params: never `local`, nor the last device of [`OWNER_PROFILE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct DevicesRevokeParams {
    /// The device.
    pub device: DeviceId,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

crate::wire::objects!(
    DevicesInviteParams,
    DevicesInviteResult,
    DeviceRow,
    DevicesListResult,
    DevicesRevokeParams,
);
