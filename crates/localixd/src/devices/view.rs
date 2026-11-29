//! What access says of every credential now: the grant of each device let in today, which device
//! each paired browser's key and each program's token is. Read whole and handed to the link's
//! keeper, so a browser that connects is decided without a read; read anew for each request to the
//! TCP port.

use std::collections::BTreeMap;
use std::path::Path;

use localixd_config::json::DevicesFile;
use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ids::DeviceId;

use super::{DEVICES_FILE, hex};
use crate::access::AccessFile;
use crate::boot::BootError;

/// Why a browser's key is not let in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyRefusal {
    /// `devices.json` holds no such key: the browser must pair first.
    #[error("this browser's key is not paired")]
    UnknownKey,
    /// The key's device may do nothing now: not listed any more, expired, or an unknown profile.
    #[error("this browser's device is revoked")]
    Revoked,
}

/// Every device's grant and every paired browser's key, as the files say now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccessView {
    /// The grant of each device let in today, `local` first (`AccessFile::grants`).
    pub grants: Vec<DeviceGrant>,
    /// The device of each browser's key, by the key's SHA-256 in hex.
    pub keys: BTreeMap<String, DeviceId>,
    /// The device of each program's token, by the token's SHA-256 in hex.
    pub tokens: BTreeMap<String, DeviceId>,
    /// Whether `local` is let in: unlisted, or listed with a known profile and not expired
    /// (`grants` holds its grant either way, every capability refused when it is not).
    pub local_admitted: bool,
}

impl AccessView {
    /// The grant of `device` when it may connect now: let in today and, but for
    /// `local`, still holding a token or a key.
    #[must_use]
    pub fn admitted(&self, device: &DeviceId) -> Option<DeviceGrant> {
        let grant = self.grants.iter().find(|grant| &grant.device == device)?;
        let holds = if *device == DeviceId::local() {
            self.local_admitted
        } else {
            self.tokens
                .values()
                .chain(self.keys.values())
                .any(|each| each == device)
        };
        holds.then(|| grant.clone())
    }

    /// The grant of the device a browser's public key is.
    ///
    /// # Errors
    /// [`KeyRefusal::UnknownKey`] for a key `devices.json` does not hold, [`KeyRefusal::Revoked`]
    /// for one whose device is not let in today.
    pub fn device_of(&self, key: &[u8; 32]) -> Result<DeviceGrant, KeyRefusal> {
        let device = self
            .keys
            .get(&hex::key_hash(key))
            .ok_or(KeyRefusal::UnknownKey)?;
        self.grants
            .iter()
            .find(|grant| &grant.device == device)
            .cloned()
            .ok_or(KeyRefusal::Revoked)
    }
}

/// Reads `access.toml` and `devices.json` in `home` (blocking: callers use `spawn_blocking`).
///
/// # Errors
/// [`BootError::Read`] when a file cannot be read, [`BootError::Config`] when one does not
/// parse.
pub fn read_view(home: &Path, env: &BTreeMap<String, String>) -> Result<AccessView, BootError> {
    let access = AccessFile::read(home, env)?;
    let local_admitted = access.grant(&DeviceId::local()).is_some();
    let grants = access.grants();
    let path = home.join(DEVICES_FILE);
    let file = match std::fs::read_to_string(&path) {
        Ok(text) => {
            DevicesFile::parse(&text).map_err(|source| BootError::Config { path, source })?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => DevicesFile::default(),
        Err(source) => return Err(BootError::Read { path, source }),
    };
    let keys = file
        .keys
        .into_iter()
        .map(|(hash, entry)| (hash.as_str().to_owned(), entry.device))
        .collect();
    let tokens = file
        .tokens
        .into_iter()
        .map(|(hash, entry)| (hash.as_str().to_owned(), entry.device))
        .collect();
    Ok(AccessView {
        grants,
        keys,
        tokens,
        local_admitted,
    })
}
