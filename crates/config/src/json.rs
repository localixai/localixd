//! The daemon's own JSON files in its home, written by the daemon alone and still checked on every
//! read, so a damaged file is said, not run. Each is written whole as JSON with two spaces and a
//! closing line break, the files' format; the private, atomic write is `localixd-fs`'s.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::ext::devices::DevicesInviteParams;
use localixd_contracts::ids::DeviceId;
use localixd_contracts::time::Timestamp;
use localixd_harness::checked_text;
use localixd_harness::definition::HarnessDefinition;
use localixd_harness::text::{TextError, within};
use serde::{Deserialize, Serialize};

use crate::error::ConfigError;

fn lower_hex(text: &str, bytes: usize) -> bool {
    text.len() == bytes * 2
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

checked_text!(
    /// A SHA-256 in lower-case hex: how a token or a key is known in `devices.json`.
    Sha256Hex,
    "a SHA-256 in hex",
    |text| lower_hex(text, 32)
);

checked_text!(
    /// A browser's X25519 public key, 32 bytes in lower-case hex.
    PublicKeyHex,
    "32 bytes in hex",
    |text| lower_hex(text, 32)
);

checked_text!(
    /// What a browser is called: 1 to 60 characters.
    BrowserName,
    "a name of 1 to 60 characters",
    |text| within(text, 1, 60)
);

/// The file's version, 2: the only one this daemon reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "u8")]
pub struct Two;

impl TryFrom<f64> for Two {
    type Error = TextError;

    fn try_from(version: f64) -> Result<Self, Self::Error> {
        (version.to_bits() == 2.0_f64.to_bits())
            .then_some(Self)
            .ok_or_else(|| TextError {
                what: "version 2",
                value: version.to_string(),
            })
    }
}

impl From<Two> for u8 {
    fn from(_: Two) -> Self {
        2
    }
}

/// A paired token: the device it names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenEntry {
    /// The device.
    pub device: DeviceId,
    /// When it was paired.
    pub created: Timestamp,
}

/// A browser's key: the device it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyEntry {
    /// The device.
    pub device: DeviceId,
    /// The browser's public key.
    pub public: PublicKeyHex,
    /// What the browser is called.
    pub name: BrowserName,
    /// When it was paired.
    pub created: Timestamp,
}

/// `devices.json` (0600), version 2: which device each paired token names (by its SHA-256, so
/// the file read by someone else opens nothing) and which device each browser's key is. What a
/// device may do is in `access.toml`, never here.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DevicesFile {
    /// Always 2.
    pub version: Two,
    /// Tokens by their SHA-256.
    pub tokens: BTreeMap<Sha256Hex, TokenEntry>,
    /// Browsers' keys by their SHA-256.
    pub keys: BTreeMap<Sha256Hex, KeyEntry>,
}

/// A JSON file's text in the files' format: two spaces, a closing line break.
fn pretty<T: Serialize>(value: &T) -> Result<String, ConfigError> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    Ok(text)
}

impl DevicesFile {
    /// Reads `devices.json`; an absent file is [`DevicesFile::default`], no device.
    ///
    /// # Errors
    /// [`ConfigError::Json`] for text that is not the file.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        Ok(serde_json::from_str(text)?)
    }

    /// The file's text.
    ///
    /// # Errors
    /// [`ConfigError::Json`], which a valid file never gives.
    pub fn print(&self) -> Result<String, ConfigError> {
        pretty(self)
    }
}

/// The harnesses `localixd harness add` installed, `harnesses.installed.json` beside
/// `harnesses.toml`: whole definitions, one per id.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Installed(Vec<HarnessDefinition>);

impl Installed {
    /// Checks that no id is listed twice.
    ///
    /// # Errors
    /// [`ConfigError::InstalledTwice`] naming the first id listed twice.
    pub fn new(definitions: Vec<HarnessDefinition>) -> Result<Self, ConfigError> {
        let mut seen = BTreeSet::new();
        if let Some(twice) = definitions.iter().find(|each| !seen.insert(&each.id)) {
            return Err(ConfigError::InstalledTwice(twice.id.clone()));
        }
        Ok(Self(definitions))
    }

    /// The definitions, in the file's order.
    #[must_use]
    pub fn definitions(&self) -> &[HarnessDefinition] {
        &self.0
    }

    /// Reads the file; an absent one is [`Installed::default`].
    ///
    /// # Errors
    /// [`ConfigError::Json`] for text that is not a list of definitions,
    /// [`ConfigError::InstalledTwice`] for an id listed twice.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        Self::new(serde_json::from_str(text)?)
    }

    /// The file's text.
    ///
    /// # Errors
    /// [`ConfigError::Json`], which a valid list never gives.
    pub fn print(&self) -> Result<String, ConfigError> {
        pretty(&self.0)
    }
}

/// `link.invite` (0600): the browser invite `localixd link` leaves when no `serve` answers to
/// take it, with the moment it runs out. It holds a pairing's pre-shared key, so it lives no
/// longer than the code it belongs to. Keys it does not know are dropped, as zod's `object` does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkInvite {
    /// The invite.
    #[serde(flatten)]
    pub invite: DevicesInviteParams,
    /// When it runs out.
    pub until: Timestamp,
}

/// What reading `link.invite` found: the invite, or that the text is not one (the file is
/// removed either way, by the caller that took it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TakenInvite {
    /// An invite.
    Invite(Box<LinkInvite>),
    /// Text that does not read as an invite.
    Unreadable,
}

impl LinkInvite {
    /// Reads the text of a taken `link.invite`.
    #[must_use]
    pub fn take(text: &str) -> TakenInvite {
        serde_json::from_str(text).map_or(TakenInvite::Unreadable, |invite| {
            TakenInvite::Invite(Box::new(invite))
        })
    }

    /// The file's text: one line of JSON, the file's format.
    ///
    /// # Errors
    /// [`ConfigError::Json`], which a valid invite never gives.
    pub fn print(&self) -> Result<String, ConfigError> {
        let mut text = serde_json::to_string(self)?;
        text.push('\n');
        Ok(text)
    }
}
