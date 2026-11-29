//! `access.toml` read at start: the grant of `local`, the device of whoever holds the socket or
//! runs `acp` (the owner's while the file does not list it), and what the core's access starts
//! from. A file that does not parse is an error said whole, as `harnesses.toml` is. Each folder the
//! file names is read to its real path here, once, so the core's gate never reads the disk (P1).

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use localixd_config::access::{AccessConfig, absolute_folder};
use localixd_contracts::access::{Decision, Decisions, DeviceGrant};
use localixd_contracts::ids::DeviceId;
use localixd_contracts::time::{Date, Timestamp};
use localixd_core::access::Settings;

use crate::boot::BootError;

/// The file's name in the daemon's folder.
pub const ACCESS_FILE: &str = "access.toml";

/// What `access.toml` says now.
#[derive(Debug, Clone)]
pub struct AccessFile {
    config: AccessConfig,
    /// The person's home (`HOME`), for `~` in a folder: `~` means the person's home, never the
    /// daemon's folder.
    person: String,
}

impl AccessFile {
    /// Reads `access.toml` in `home`; no file is no device listed.
    ///
    /// # Errors
    /// [`BootError::Read`] when it cannot be read, [`BootError::Config`] when it does not parse.
    pub fn read(home: &Path, env: &BTreeMap<String, String>) -> Result<Self, BootError> {
        let path = home.join(ACCESS_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(source) => return Err(BootError::Read { path, source }),
        };
        let config =
            AccessConfig::parse(&text).map_err(|source| BootError::Config { path, source })?;
        let person = env.get("HOME").cloned().unwrap_or_else(|| "/".to_owned());
        Ok(Self { config, person })
    }

    /// A folder of the file by its real path: absolute, `~` as the person's home, links
    /// followed; one that does not exist stays as written.
    fn real(&self, folder: &str) -> String {
        let at = absolute_folder(folder, &self.person);
        std::fs::canonicalize(&at).map_or(at, |real| real.to_string_lossy().into_owned())
    }

    /// What the device `local` may do today. A `local` the file lists with a profile nobody
    /// knows, or expired, gets nothing: every capability refused.
    #[must_use]
    pub fn local(&self) -> DeviceGrant {
        let real = |folder: &str| self.real(folder);
        today()
            .and_then(|day| self.config.local_grant(&day, &real))
            .unwrap_or_else(|| DeviceGrant {
                device: DeviceId::local(),
                name: "This machine".to_owned(),
                decisions: Decisions::all(Decision::Deny),
                folders: None,
                harnesses: None,
            })
    }

    /// What the core's access starts from: the daemon's own folder by its real path, and how long
    /// an ask waits.
    #[must_use]
    pub fn settings(&self, home: &Path) -> Settings {
        let home = std::fs::canonicalize(home).unwrap_or_else(|_missing| home.to_path_buf());
        Settings {
            home: Some(home.to_string_lossy().into_owned()),
            ask_timeout: Duration::from_secs(u64::from(self.config.ask_timeout_seconds())),
        }
    }
}

/// Today in UTC, as `access.toml`'s `expires` is compared with; none for a clock the format
/// cannot say (past the year 9999), when no device is let in.
fn today() -> Option<Date> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    let moment = Timestamp::from_unix_millis(millis)?;
    Date::try_from(moment.as_str().get(..10)?.to_owned()).ok()
}

impl AccessFile {
    /// What `device` may do today (what `devices show` says): none for a device not listed, expired
    /// or of a profile nobody knows; `local` unlisted is the owner. Whether it still holds a token
    /// or a key is not asked.
    #[must_use]
    pub fn grant(&self, device: &DeviceId) -> Option<DeviceGrant> {
        let day = today()?;
        let real = |folder: &str| self.real(folder);
        if *device == DeviceId::local() {
            self.config.local_grant(&day, &real)
        } else {
            self.config.grant_for(device, &day, &real)
        }
    }

    /// Every device let in today, with its grant: `local` first ([`AccessFile::local`]), then
    /// each device the file lists whose profile is known and that has not expired. Whether a paired
    /// device still holds a token or a key is `devices.json`'s (`crate::devices::AccessView`).
    #[must_use]
    pub fn grants(&self) -> Vec<DeviceGrant> {
        let local = DeviceId::local();
        let mut grants = Vec::with_capacity(self.config.devices.len() + 1);
        grants.push(self.local());
        let Some(day) = today() else {
            return grants;
        };
        let real = |folder: &str| self.real(folder);
        for id in self.config.devices.keys().filter(|id| **id != local) {
            if let Some(grant) = self.config.grant_for(id, &day, &real) {
                grants.push(grant);
            }
        }
        grants
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tilde_in_a_folder_is_the_persons_home() {
        let home = std::env::temp_dir().join(format!("localixd-access-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let toml = "[devices.local]\nprofile = \"chat\"\nfolders = [\"~/code\", \"~\"]\n";
        std::fs::write(home.join("access.toml"), toml).unwrap();
        let env = BTreeMap::from([("HOME".to_owned(), "/nonexistent/person".to_owned())]);
        let grant = AccessFile::read(&home, &env).unwrap().local();
        std::fs::remove_dir_all(&home).unwrap();
        let folders = grant.folders.unwrap();
        assert_eq!(folders, ["/nonexistent/person/code", "/nonexistent/person"]);
    }
}
