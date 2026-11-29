//! The wire of a link stream: what a browser and the daemon say through the service's relay,
//! which carries only binary frames and reads none. The first frame, the browser's, starts with a
//! byte in the clear that names the handshake after it; a daemon that does not know the byte closes
//! 4426.

use serde::{Deserialize, Serialize};

use crate::wire::chars_within;

/// The handshakes a stream may open with; a new scheme takes a new byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum E2eKind {
    /// `0x01`: `Noise_IK_25519_AESGCM_SHA256` to a daemon whose key the browser pinned.
    Open,
    /// `0x02`, then the invite's 16-byte nameplate: `Noise_XXpsk3_25519_AESGCM_SHA256` under an
    /// invite's pre-shared key.
    Pair,
}

impl E2eKind {
    /// The byte the kind is in the clear.
    #[must_use]
    pub const fn byte(self) -> u8 {
        match self {
            Self::Open => 0x01,
            Self::Pair => 0x02,
        }
    }

    /// The kind a first byte names, if any this daemon knows ([`E2eClose::Outdated`] if not).
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0x01 => Some(Self::Open),
            0x02 => Some(Self::Pair),
            _ => None,
        }
    }
}

/// The Noise prologue is this label's UTF-8 followed by the first frame's clear header (the kind
/// byte, and for `pair` the nameplate), so nothing sent in the clear can be changed unseen.
pub const E2E_PROLOGUE_LABEL: &[u8] = b"localix-e2e/1\0";
/// Bytes of a nameplate after the `pair` byte.
pub const E2E_NAMEPLATE_BYTES: usize = 16;

/// How the daemon closes a link stream it will not serve. Text frames on a stream are closed
/// 1003 by both the relay and the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum E2eClose {
    /// A frame did not decrypt or was out of place (tampered, replayed, dropped, a wrong key).
    Failed,
    /// The browser's key is no device here, the device was revoked, or no invite has the
    /// nameplate.
    Refused,
    /// The first byte is no kind this daemon knows: the browser or the daemon is to be updated.
    Outdated,
}

impl E2eClose {
    /// The WebSocket close code.
    #[must_use]
    pub const fn code(self) -> u16 {
        match self {
            Self::Failed => 4400,
            Self::Refused => 4403,
            Self::Outdated => 4426,
        }
    }
}

/// The close reasons, said in the clear to the browser so it can tell its states apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum E2eCloseReason {
    /// With [`E2eClose::Failed`].
    Failed,
    /// The first message of an open did not open: the browser pinned another key than this
    /// machine's, or the relay changed the message. A hint only, as any close is.
    KeyMismatch,
    /// The browser's key is no device here.
    UnknownKey,
    /// No invite has the nameplate.
    NoInvite,
    /// The device was revoked.
    Revoked,
    /// With [`E2eClose::Outdated`].
    Outdated,
}

impl E2eCloseReason {
    /// The reason as the close frame carries it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "e2e_failed",
            Self::KeyMismatch => "key_mismatch",
            Self::UnknownKey => "unknown_key",
            Self::NoInvite => "no_invite",
            Self::Revoked => "revoked",
            Self::Outdated => "update",
        }
    }

    /// The close code it goes with.
    #[must_use]
    pub const fn close(self) -> E2eClose {
        match self {
            Self::Failed | Self::KeyMismatch => E2eClose::Failed,
            Self::UnknownKey | Self::NoInvite | Self::Revoked => E2eClose::Refused,
            Self::Outdated => E2eClose::Outdated,
        }
    }
}

/// The payload of a pairing's third message: what the browser calls itself, as UTF-8 JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct PairingHello {
    /// The name, trimmed, 1 to 60 characters.
    #[serde(deserialize_with = "hello_name")]
    pub name: String,
}

fn hello_name<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name = String::deserialize(deserializer)?;
    let kept = name.trim();
    if chars_within(kept, 1, 60) {
        Ok(kept.to_owned())
    } else {
        Err(serde::de::Error::custom("a name of 1 to 60 characters"))
    }
}

/// The device id of a browser's key: `web-` and the first `length` hex characters of the
/// SHA-256 of its 32-byte public key (8, more when two keys share them).
#[must_use]
pub fn browser_device_id(key_hash_hex: &str, length: usize) -> String {
    let prefix: String = key_hash_hex.chars().take(length).collect();
    format!("web-{prefix}")
}

crate::wire::objects!(PairingHello,);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_reads_back_from_its_byte_and_no_other_byte_is_one() {
        for kind in [E2eKind::Open, E2eKind::Pair] {
            assert_eq!(E2eKind::from_byte(kind.byte()), Some(kind));
        }
        let known = (0..=u8::MAX).filter(|byte| E2eKind::from_byte(*byte).is_some());
        assert_eq!(known.count(), 2);
    }

    #[test]
    fn the_close_codes_and_reasons_are_the_bun_daemons() {
        assert_eq!(
            [E2eClose::Failed, E2eClose::Refused, E2eClose::Outdated].map(E2eClose::code),
            [4400, 4403, 4426]
        );
        assert_eq!(E2eCloseReason::KeyMismatch.close(), E2eClose::Failed);
        assert_eq!(E2eCloseReason::Outdated.as_str(), "update");
        assert_eq!(E2E_PROLOGUE_LABEL.len(), 14);
    }

    #[test]
    fn a_hello_name_is_trimmed_and_bounded() {
        let hello: PairingHello = serde_json::from_str(r#"{"name":"  Phone "}"#).unwrap();
        assert_eq!(hello.name, "Phone");
        assert!(serde_json::from_str::<PairingHello>(r#"{"name":"   "}"#).is_err());
        assert_eq!(browser_device_id("0123456789abcdef", 8), "web-01234567");
    }
}
