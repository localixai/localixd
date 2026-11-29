//! Every device of this machine: `local` first (this machine's user), then those `access.toml`
//! lists, each with its browser key's fingerprint, when it first paired and when `access.log` last
//! saw it connect (`lastSeen`, as far as the log still goes back).

use std::collections::BTreeMap;
use std::path::Path;

use localixd_config::access::{AccessConfig, Device};
use localixd_config::json::DevicesFile;
use localixd_contracts::ext::devices::{DeviceRow, DevicesListResult, RowName};
use localixd_contracts::ids::DeviceId;
use localixd_contracts::time::{Date, Timestamp};
use localixd_contracts::wire::NonEmpty;
use serde::Serialize;

use super::{DevicesError, hex, profile_names, read_access, read_devices};

/// One device as `localixd devices list` shows it: its row, and how many tokens it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceLine {
    /// Its id.
    pub id: DeviceId,
    /// What it is called.
    pub name: String,
    /// Its profile.
    pub profile: String,
    /// The last day it may connect.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires: Option<Date>,
    /// How many paired tokens name it.
    pub tokens: usize,
    /// A browser's key fingerprint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// When its first token or key was paired.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<Timestamp>,
    /// Its last connection in `access.log`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<Timestamp>,
}

/// When each device first paired: its earliest token or key (ISO moments sort as text).
fn first_paired(file: &DevicesFile) -> BTreeMap<DeviceId, Timestamp> {
    let mut created: BTreeMap<DeviceId, Timestamp> = BTreeMap::new();
    let tokens = file
        .tokens
        .values()
        .map(|token| (&token.device, &token.created));
    let keys = file.keys.values().map(|key| (&key.device, &key.created));
    for (device, at) in tokens.chain(keys) {
        let earlier = created
            .get(device)
            .is_none_or(|first| at.as_str() < first.as_str());
        if earlier {
            created.insert(device.clone(), at.clone());
        }
    }
    created
}

/// When each device paired first and connected last.
struct Dates {
    created: BTreeMap<DeviceId, Timestamp>,
    seen: BTreeMap<String, Timestamp>,
}

fn line(id: &DeviceId, entry: Option<&Device>, file: &DevicesFile, dates: &Dates) -> DeviceLine {
    let local = *id == DeviceId::local();
    let name = entry.and_then(|entry| entry.name.as_ref()).map_or_else(
        || {
            if local {
                "This machine".to_owned()
            } else {
                id.to_string()
            }
        },
        |name| name.as_str().to_owned(),
    );
    DeviceLine {
        id: id.clone(),
        name,
        profile: entry.map_or_else(
            || "owner".to_owned(),
            |entry| entry.profile.as_str().to_owned(),
        ),
        expires: entry.and_then(|entry| entry.expires.clone()),
        tokens: file
            .tokens
            .values()
            .filter(|token| &token.device == id)
            .count(),
        key: file
            .keys
            .values()
            .filter(|key| &key.device == id)
            .find_map(|key| hex::fingerprint(key.public.as_str())),
        created: dates.created.get(id).cloned(),
        last_seen: dates.seen.get(id.as_str()).cloned(),
    }
}

fn lines_of(home: &Path, config: &AccessConfig, file: &DevicesFile) -> Vec<DeviceLine> {
    let dates = Dates {
        created: first_paired(file),
        seen: crate::access_log::last_seen(home),
    };
    let local = DeviceId::local();
    let mut lines = Vec::with_capacity(config.devices.len() + 1);
    lines.push(line(&local, config.devices.get(&local), file, &dates));
    for (id, entry) in config.devices.iter().filter(|(id, _)| **id != local) {
        lines.push(line(id, Some(entry), file, &dates));
    }
    lines
}

/// Every device: `local` first, then those `access.toml` lists, in its order of ids.
///
/// # Errors
/// [`DevicesError`] when either file does not read.
pub fn device_lines(home: &Path) -> Result<Vec<DeviceLine>, DevicesError> {
    let (_, config) = read_access(home)?;
    let file = read_devices(home)?;
    Ok(lines_of(home, &config, &file))
}

/// The devices as `_ai.localix/devices/list` answers them, with the profiles an invite may
/// name: what `localixd devices list` shows, less the token count, a browser's key as
/// `fingerprint`.
///
/// # Errors
/// [`DevicesError`] when either file does not read, or a row's name or profile is not one the
/// wire takes.
pub fn list_devices(home: &Path) -> Result<DevicesListResult, DevicesError> {
    let (_, config) = read_access(home)?;
    let file = read_devices(home)?;
    let mut devices = Vec::with_capacity(config.devices.len() + 1);
    for line in lines_of(home, &config, &file) {
        devices.push(DeviceRow {
            id: line.id,
            name: RowName::try_from(line.name)?,
            profile: NonEmpty::try_from(line.profile)?,
            fingerprint: line.key,
            created: line.created,
            last_seen: line.last_seen,
            expires: line.expires,
        });
    }
    let mut profiles = Vec::new();
    for name in profile_names(&config) {
        profiles.push(NonEmpty::try_from(name)?);
    }
    Ok(DevicesListResult {
        devices,
        profiles,
        meta: None,
    })
}
