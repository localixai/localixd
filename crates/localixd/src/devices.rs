//! What `localixd devices` and the devices calls do to the home's files: `access.toml` for what a
//! device may do, `devices.json` for the hash of its token or its browser's key. A running daemon
//! sees each change by its watch, and a revoke made through it at once ([`DevicesKeeper`]).
//!
//! Every function here is blocking (files): an async caller runs it with `spawn_blocking`.

mod change;
mod edit;
mod hex;
mod keeper;
mod list;
mod rule;
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests;
mod view;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use localixd_config::ConfigError;
use localixd_config::access::{AccessConfig, BuiltIn};
use localixd_config::json::DevicesFile;
use localixd_contracts::time::Timestamp;
use localixd_fs::builds::{Unpacked, replace_private};

pub use change::{add_browser, revoke_device};
pub(crate) use edit::base64url;
pub use edit::{Added, add_device, set_device};
pub use keeper::{DevicesKeeper, DevicesLink};
pub use list::{DeviceLine, device_lines, list_devices};
pub use rule::{capability_name, rule_device};
pub use view::{AccessView, KeyRefusal, read_view};

pub(crate) use hex::{decode32 as decode_key, encode as encode_hex};

use crate::access::ACCESS_FILE;

/// `devices.json`'s name in the daemon's folder.
pub const DEVICES_FILE: &str = "devices.json";

/// Why a change to the devices did not happen.
#[derive(Debug, thiserror::Error)]
pub enum DevicesError {
    /// A file could not be read.
    #[error("{}: {source}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: std::io::Error,
    },
    /// A file says something the daemon does not take.
    #[error("{}: {source}", path.display())]
    Config {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        #[source]
        source: ConfigError,
    },
    /// A file could not be written.
    #[error("{}: {source}", path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        #[source]
        source: Unpacked,
    },
    /// The person's or the caller's mistake (an unknown device or profile, `local`), said as it
    /// is.
    #[error("{0}")]
    Refused(String),
    /// A value of the files that the wire's types do not take (a bug, or a file edited by hand).
    #[error("a device's row: {0}")]
    Row(#[from] localixd_contracts::wire::WireError),
}

/// A file's text; an absent file is the empty text.
fn read_text(path: &Path) -> Result<String, DevicesError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(source) => Err(DevicesError::Read {
            path: path.to_owned(),
            source,
        }),
    }
}

/// `access.toml`'s text and what it says.
fn read_access(home: &Path) -> Result<(String, AccessConfig), DevicesError> {
    let path = home.join(ACCESS_FILE);
    let text = read_text(&path)?;
    let config =
        AccessConfig::parse(&text).map_err(|source| DevicesError::Config { path, source })?;
    Ok((text, config))
}

/// What `access.toml` says now; an absent file lists no device.
pub(crate) fn read_config(home: &Path) -> Result<AccessConfig, DevicesError> {
    read_access(home).map(|(_, config)| config)
}

/// `devices.json`; an absent file holds no device.
fn read_devices(home: &Path) -> Result<DevicesFile, DevicesError> {
    let path = home.join(DEVICES_FILE);
    let text = read_text(&path)?;
    if text.is_empty() {
        return Ok(DevicesFile::default());
    }
    DevicesFile::parse(&text).map_err(|source| DevicesError::Config { path, source })
}

/// Writes `text` over the home's file `name`, private and whole (S4).
fn write(home: &Path, name: &str, text: &str) -> Result<(), DevicesError> {
    let path = home.join(name);
    replace_private(&path, text.as_bytes()).map_err(|source| DevicesError::Write { path, source })
}

fn write_devices(home: &Path, file: &DevicesFile) -> Result<(), DevicesError> {
    let path = home.join(DEVICES_FILE);
    let text = file
        .print()
        .map_err(|source| DevicesError::Config { path, source })?;
    write(home, DEVICES_FILE, &text)
}

/// The profiles `access.toml` can grant: the built-in ones in their order, then the person's.
fn profile_names(config: &AccessConfig) -> Vec<String> {
    let mut names: Vec<String> = BuiltIn::ALL
        .iter()
        .map(|each| each.name().to_owned())
        .collect();
    for name in config.profiles.keys() {
        if BuiltIn::named(name.as_str()).is_none() {
            names.push(name.as_str().to_owned());
        }
    }
    names
}

/// Whether `access.toml` can grant `profile`: a built-in one or one it defines.
#[must_use]
pub fn has_profile(config: &AccessConfig, profile: &str) -> bool {
    BuiltIn::named(profile).is_some() || config.profiles.keys().any(|name| name.as_str() == profile)
}

/// Refuses a profile `access.toml` cannot grant.
fn check_profile(config: &AccessConfig, profile: &str) -> Result<(), DevicesError> {
    if has_profile(config, profile) {
        return Ok(());
    }
    let names = profile_names(config).join(", ");
    Err(DevicesError::Refused(format!(
        "no profile {profile}; one of {names}"
    )))
}

/// The wall clock now; none past the year 9999.
fn now() -> Option<Timestamp> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    Timestamp::from_unix_millis(millis)
}
