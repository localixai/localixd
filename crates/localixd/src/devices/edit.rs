//! A program paired with a token, and a device changed: `access.toml` edited through
//! `AccessConfig::edit`, its comments kept, then the token's hash in `devices.json`. A running
//! daemon sees each change by its watch.

use std::path::Path;

use localixd_config::access::{AccessConfig, AccessProfile, Device, DeviceName, Folder};
use localixd_config::daemon::DaemonSettings;
use localixd_config::json::{Sha256Hex, TokenEntry};
use localixd_contracts::ids::{DeviceId, HarnessId};
use localixd_contracts::time::Date;
use sha2::{Digest as _, Sha256};

use super::{
    DevicesError, check_profile, hex, now, read_access, read_devices, read_text, write,
    write_devices,
};
use crate::access::ACCESS_FILE;
use crate::devices_command::{Changes, Expiry};

/// The profile a program is paired with when neither `--profile` nor
/// `defaults.pairing_profile` names one.
const DEFAULT_PAIRING_PROFILE: &str = "chat";

/// A program paired: its id, profile, its token (shown once, kept only as its hash) and the
/// address it connects to when `daemon.toml` sets a TCP port.
#[derive(Debug)]
pub struct Added {
    /// The device.
    pub id: DeviceId,
    /// Its profile.
    pub profile: String,
    /// The token, `lxd_` and 32 random bytes in URL-safe base64.
    pub token: String,
    /// `ws://<host>:<port>/acp`, when the daemon listens on a port.
    pub address: Option<String>,
}

fn refused(error: &impl std::fmt::Display) -> DevicesError {
    DevicesError::Refused(error.to_string())
}

/// URL-safe base64 without padding (RFC 4648 section 5), as `Buffer.toString('base64url')`.
pub(crate) fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let symbol = |index: u32| char::from(ALPHABET[(index & 63) as usize]);
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let [a, b, c] = [0, 1, 2].map(|at| u32::from(chunk.get(at).copied().unwrap_or(0)));
        let joined = (a << 16) | (b << 8) | c;
        out.push(symbol(joined >> 18));
        out.push(symbol(joined >> 12));
        if chunk.len() > 1 {
            out.push(symbol(joined >> 6));
        }
        if chunk.len() > 2 {
            out.push(symbol(joined));
        }
    }
    out
}

/// A paired device's token: `lxd_` (a prefix secret scanners find in a leaked paste) and 32
/// random bytes.
fn new_token() -> Result<String, DevicesError> {
    let mut bytes = [0_u8; 32];
    localixd_e2e::random(&mut bytes).map_err(|error| refused(&error))?;
    Ok(format!("lxd_{}", base64url(&bytes)))
}

/// A device id from its name: lowercase words joined by dashes, at most 56 characters, made
/// unique among the file's devices; never `local`.
fn id_for(name: &str, config: &AccessConfig) -> Result<DeviceId, DevicesError> {
    let mut base = String::with_capacity(name.len());
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            base.push(ch);
        } else if !base.ends_with('-') {
            base.push('-');
        }
    }
    let mut base: String = base.trim_matches('-').chars().take(56).collect();
    if base.is_empty() {
        "device".clone_into(&mut base);
    }
    let taken = |id: &str| {
        DeviceId::try_from(id.to_owned()).is_ok_and(|id| config.devices.contains_key(&id))
    };
    let mut id = if base == DeviceId::local().as_str() {
        format!("{base}-2")
    } else {
        base.clone()
    };
    let mut n = 2_u32;
    while taken(&id) {
        id = format!("{base}-{n}");
        n = n.saturating_add(1);
    }
    DeviceId::try_from(id).map_err(|error| refused(&error))
}

/// A folder as `access.toml` keeps it: `~` and `~/…` as written, anything else absolute (a
/// relative one from where the command runs).
fn folder_of(folder: &str) -> Result<Folder, DevicesError> {
    let kept = if folder == "~" || folder.starts_with("~/") || folder.starts_with('/') {
        folder.to_owned()
    } else {
        let here = std::env::current_dir().map_err(|error| refused(&error))?;
        let joined = format!("{}/{folder}", here.display());
        localixd_contracts::access::normal(&joined).unwrap_or(joined)
    };
    Folder::try_from(kept).map_err(|error| refused(&error))
}

/// Puts `changes` on `entry`, each value checked as `access.toml` takes it.
fn apply(entry: &mut Device, changes: &Changes) -> Result<(), DevicesError> {
    if let Some(name) = &changes.name {
        entry.name = Some(DeviceName::try_from(name.clone()).map_err(|error| refused(&error))?);
    }
    if let Some(profile) = &changes.profile {
        entry.profile =
            AccessProfile::try_from(profile.clone()).map_err(|error| refused(&error))?;
    }
    if let Some(folders) = &changes.folders {
        entry.folders = Some(
            folders
                .iter()
                .map(|folder| folder_of(folder))
                .collect::<Result<_, _>>()?,
        );
    }
    if let Some(harnesses) = &changes.harnesses {
        let ids = harnesses
            .iter()
            .map(|id| HarnessId::try_from(id.clone()).map_err(|error| refused(&error)))
            .collect::<Result<_, _>>()?;
        entry.harnesses = Some(ids);
    }
    match &changes.expires {
        None => {}
        Some(Expiry::Never) => entry.expires = None,
        Some(Expiry::On(day)) => {
            entry.expires = Some(Date::try_from(day.clone()).map_err(|error| refused(&error))?);
        }
    }
    Ok(())
}

/// `access.toml` after `change`, which may refuse, written back with its comments kept.
fn change_access(
    home: &Path,
    change: impl FnOnce(&mut AccessConfig) -> Result<(), DevicesError>,
) -> Result<(), DevicesError> {
    let (text, mut config) = read_access(home)?;
    change(&mut config)?;
    let edited = AccessConfig::edit(&text, |meant| *meant = config).map_err(|source| {
        DevicesError::Config {
            path: home.join(ACCESS_FILE),
            source,
        }
    })?;
    write(home, ACCESS_FILE, &edited.text)
}

/// Pairs a program: its entry in `access.toml`, then its token's hash in `devices.json`.
///
/// # Errors
/// [`DevicesError::Refused`] for a profile `access.toml` cannot grant or a value it does not
/// take; the files' errors when they do not read or write.
pub fn add_device(home: &Path, name: &str, changes: &Changes) -> Result<Added, DevicesError> {
    let mut made = None;
    change_access(home, |config| {
        let profile = changes
            .profile
            .clone()
            .or_else(|| {
                let defaults = config.defaults.as_ref()?;
                Some(defaults.pairing_profile.as_ref()?.to_string())
            })
            .unwrap_or_else(|| DEFAULT_PAIRING_PROFILE.to_owned());
        check_profile(config, &profile)?;
        let id = id_for(name, config)?;
        let mut entry = Device {
            name: None,
            profile: AccessProfile::try_from(profile.clone()).map_err(|error| refused(&error))?,
            allow: None,
            ask: None,
            deny: None,
            folders: None,
            harnesses: None,
            expires: None,
        };
        let named = Changes {
            name: Some(name.to_owned()),
            profile: Some(profile.clone()),
            ..changes.clone()
        };
        apply(&mut entry, &named)?;
        config.devices.insert(id.clone(), entry);
        made = Some((id, profile));
        Ok(())
    })?;
    let (id, profile) = made.ok_or_else(|| refused(&"access.toml was not changed"))?;
    let token = new_token()?;
    let mut file = read_devices(home)?;
    let created = now().ok_or_else(|| refused(&"the clock is past 9999"))?;
    let hash = hex::encode(Sha256::digest(token.as_bytes()).as_slice());
    let hash = Sha256Hex::try_from(hash).map_err(|error| refused(&error))?;
    let entry = TokenEntry {
        device: id.clone(),
        created,
    };
    file.tokens.insert(hash, entry);
    write_devices(home, &file)?;
    let settings = home.join("daemon.toml");
    let settings =
        DaemonSettings::parse(&read_text(&settings)?).map_err(|source| DevicesError::Config {
            path: settings,
            source,
        })?;
    let address = settings
        .listen
        .tcp
        .map(|tcp| format!("ws://{}:{}/acp", tcp.hostname, tcp.port));
    Ok(Added {
        id,
        profile,
        token,
        address,
    })
}

/// Changes one device's entry; `local` unlisted starts from the owner's profile.
pub(super) fn change_device(
    home: &Path,
    id: &str,
    change: impl FnOnce(&mut Device) -> Result<(), DevicesError>,
) -> Result<(), DevicesError> {
    let unknown =
        || DevicesError::Refused(format!("no device {id}; localixd devices list shows them"));
    let device = DeviceId::try_from(id.to_owned()).map_err(|_unlike| unknown())?;
    change_access(home, |config| {
        let mut entry = match config.devices.get(&device) {
            Some(entry) => entry.clone(),
            None if device == DeviceId::local() => Device {
                name: None,
                profile: AccessProfile::try_from("owner".to_owned())
                    .map_err(|error| refused(&error))?,
                allow: None,
                ask: None,
                deny: None,
                folders: None,
                harnesses: None,
                expires: None,
            },
            None => return Err(unknown()),
        };
        change(&mut entry)?;
        check_profile(config, entry.profile.as_str())?;
        config.devices.insert(device, entry);
        Ok(())
    })
}

/// `devices set`: a device's name, profile, folders, harnesses or expiry.
///
/// # Errors
/// [`DevicesError::Refused`] for a device neither listed nor `local`, a profile nobody knows or a
/// value `access.toml` does not take; the files' errors.
pub fn set_device(home: &Path, id: &str, changes: &Changes) -> Result<(), DevicesError> {
    change_device(home, id, |entry| apply(entry, changes))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    use super::*;

    #[test]
    fn base64url_is_rfc_4648s_without_padding() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
        assert_eq!(new_token().unwrap().len(), 4 + 43);
    }

    #[test]
    fn an_id_is_made_of_the_name_and_kept_unique() {
        let config = AccessConfig::parse(
            "[devices.my-ci-box]\nprofile = \"chat\"\n[devices.local-2]\nprofile = \"chat\"\n",
        )
        .unwrap();
        assert_eq!(
            id_for("My CI box", &config).unwrap().as_str(),
            "my-ci-box-2"
        );
        assert_eq!(id_for("  --  ", &config).unwrap().as_str(), "device");
        assert_eq!(id_for("Local", &config).unwrap().as_str(), "local-3");
    }
}
