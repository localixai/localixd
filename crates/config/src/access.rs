//! `access.toml` in the daemon's home: what each device may do. The person edits it by hand as
//! freely as the daemon does through `localixd devices`; the daemon's edits keep the rest of the
//! file as it was written. Token hashes live elsewhere (`devices.json`), never here.
//!
//! The shell reads the file and computes each device's grant here (`grant.rs`); the core's gate
//! reads only the grant, `localixd-contracts`' `DeviceGrant`.

use std::collections::BTreeMap;

use localixd_contracts::access::Capability;
use localixd_contracts::ids::{DeviceId, HarnessId};
use localixd_contracts::time::Date;
use localixd_harness::text::present;
use serde::{Deserialize, Serialize};

use crate::edit::{Doc, Edited, Fields, fields_of, fresh};
use crate::error::ConfigError;

mod grant;
mod texts;

pub use grant::{BuiltIn, absolute_folder};
pub use texts::{AccessProfile, AskTimeout, DeviceName, Folder};

/// The file's `[defaults]`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessDefaults {
    /// The profile a newly paired device is offered.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pairing_profile: Option<AccessProfile>,
    /// How long an asked call waits for the owner; past it, it is refused.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ask_timeout_seconds: Option<AskTimeout>,
}

/// A profile of the person's own, `[profiles.<name>]`: allow, ask and deny lists and the folders
/// and harnesses that scope them. (The rules are written out here and in [`Device`] rather than
/// flattened: serde cannot refuse unknown keys through a flattened struct.)
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// A built-in profile this one starts from.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub extends: Option<AccessProfile>,
    /// Allowed without asking.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub allow: Option<Vec<Capability>>,
    /// Asked of the owner each time.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ask: Option<Vec<Capability>>,
    /// Refused.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub deny: Option<Vec<Capability>>,
    /// The folders the scoped capabilities count in; absent means every folder.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub folders: Option<Vec<Folder>>,
    /// The harnesses they count for; absent means every harness.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub harnesses: Option<Vec<HarnessId>>,
}

/// One device, `[devices.<id>]`: its profile and its own rules over the profile's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// What the person calls it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub name: Option<DeviceName>,
    /// The profile it starts from.
    pub profile: AccessProfile,
    /// Allowed without asking.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub allow: Option<Vec<Capability>>,
    /// Asked of the owner each time.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ask: Option<Vec<Capability>>,
    /// Refused.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub deny: Option<Vec<Capability>>,
    /// The folders the scoped capabilities count in; absent means every folder.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub folders: Option<Vec<Folder>>,
    /// The harnesses they count for; absent means every harness.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub harnesses: Option<Vec<HarnessId>>,
    /// After this day the device is refused, as if revoked.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub expires: Option<Date>,
}

/// What `access.toml` says. An empty `[profiles]` or `[devices]` says what their absence says.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessConfig {
    /// The defaults.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub defaults: Option<AccessDefaults>,
    /// The person's own profiles.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<AccessProfile, Profile>,
    /// What each device may do.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub devices: BTreeMap<DeviceId, Device>,
}

const DEFAULTS_KEYS: [&str; 2] = ["pairing_profile", "ask_timeout_seconds"];
const PROFILE_KEYS: [&str; 6] = ["extends", "allow", "ask", "deny", "folders", "harnesses"];
const DEVICE_KEYS: [&str; 8] = [
    "name",
    "profile",
    "allow",
    "ask",
    "deny",
    "folders",
    "harnesses",
    "expires",
];

/// Every table of a config: its path and its fields, in the order a file written afresh has them.
fn tables(config: &AccessConfig) -> Result<Vec<(Vec<String>, Fields)>, ConfigError> {
    let mut tables = Vec::with_capacity(1 + config.profiles.len() + config.devices.len());
    if let Some(defaults) = &config.defaults {
        tables.push((
            vec!["defaults".to_owned()],
            fields_of(defaults, &DEFAULTS_KEYS)?,
        ));
    }
    for (name, profile) in &config.profiles {
        let path = vec!["profiles".to_owned(), name.to_string()];
        tables.push((path, fields_of(profile, &PROFILE_KEYS)?));
    }
    for (id, device) in &config.devices {
        let path = vec!["devices".to_owned(), id.to_string()];
        tables.push((path, fields_of(device, &DEVICE_KEYS)?));
    }
    Ok(tables)
}

impl AccessConfig {
    /// Reads `access.toml`; an absent file is the empty text, which is no device at all.
    ///
    /// # Errors
    /// [`ConfigError::Toml`] for text that is not TOML or a key or value the file does not take.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        Ok(toml::from_str(text)?)
    }

    /// The whole file written afresh.
    ///
    /// # Errors
    /// [`ConfigError::Write`], which a valid config never gives.
    pub fn print(&self) -> Result<String, ConfigError> {
        Ok(fresh(&tables(self)?))
    }

    /// The text of `access.toml` after `change` is made to what `text` says. Each table whose
    /// meaning changed is edited in the text, keeping the person's comments and order; when the
    /// result does not read back as meant, the file is written afresh instead.
    ///
    /// # Errors
    /// [`ConfigError::Toml`] when `text` is not a valid `access.toml`, writing nothing.
    pub fn edit(text: &str, change: impl FnOnce(&mut Self)) -> Result<Edited<Self>, ConfigError> {
        let before = Self::parse(text)?;
        let mut meant = before.clone();
        change(&mut meant);
        if let Some(edited) = edited_in_place(text, &before, &meant)? {
            return Ok(Edited {
                text: edited,
                config: meant,
                rewritten: false,
            });
        }
        Ok(Edited {
            text: meant.print()?,
            config: meant,
            rewritten: true,
        })
    }
}

/// `text` with every changed table edited, when the result reads back as `meant`.
fn edited_in_place(
    text: &str,
    before: &AccessConfig,
    meant: &AccessConfig,
) -> Result<Option<String>, ConfigError> {
    let Ok(mut doc) = Doc::parse(text) else {
        return Ok(None);
    };
    let (was, now) = (tables(before)?, tables(meant)?);
    let find = |list: &[(Vec<String>, Fields)], path: &[String]| {
        list.iter()
            .find_map(|(at, fields)| (at.as_slice() == path).then_some(fields.clone()))
    };
    let mut paths: Vec<&Vec<String>> = Vec::with_capacity(was.len() + now.len());
    for (path, _) in was.iter().chain(&now) {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    let mut placed = true;
    let mut changed = false;
    for path in paths {
        let (old, new) = (find(&was, path), find(&now, path));
        if old != new {
            changed = true;
            let keys: Vec<&str> = path.iter().map(String::as_str).collect();
            placed &= doc.edit_table(&keys, old.as_ref(), new.as_ref());
        }
    }
    if !changed {
        // Nothing to say otherwise: the text as the person wrote it, to its last byte.
        return Ok(Some(text.to_owned()));
    }
    let edited = doc.text();
    let holds = placed && AccessConfig::parse(&edited).is_ok_and(|read| &read == meant);
    Ok(holds.then_some(edited))
}
