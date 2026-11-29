//! Ids parsed at the edge (api-parse-dont-validate): once a value is one of these, it is valid,
//! and the type says what it names (type-newtype-ids). Each takes what the zod contract takes,
//! no more and no less (`tests/schema.rs`).

use crate::wire::{opaque, text};

/// Why a text is not an id of its kind.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    /// A harness id is lowercase letters, digits and dashes, starting with a letter.
    #[error("not a harness id: {0:?}")]
    Harness(String),
}

opaque!(
    /// One of the daemon's own session ids: the one clients see, mapped to a harness session in
    /// the store (D5).
    SessionId
);

/// A harness's id: opaque everywhere (D1), routed and filtered by only.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct HarnessId(String);

impl HarnessId {
    /// The id as the wire carries it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for HarnessId {
    type Error = IdError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let valid = text.as_bytes().split_first().is_some_and(|(first, rest)| {
            first.is_ascii_lowercase()
                && rest
                    .iter()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
        });
        if valid {
            Ok(Self(text))
        } else {
            Err(IdError::Harness(text))
        }
    }
}

impl From<HarnessId> for String {
    fn from(id: HarnessId) -> Self {
        id.0
    }
}

impl std::fmt::Display for HarnessId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// `[a-z0-9]` and then up to 63 of `[a-z0-9_-]`: a key of `access.toml` (a device, a profile as an
/// invite names it).
fn key_name(text: &str) -> Option<&str> {
    let (first, rest) = text.as_bytes().split_first()?;
    let lower_digit = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    (lower_digit(first)
        && rest.len() <= 63
        && rest
            .iter()
            .all(|byte| lower_digit(byte) || *byte == b'_' || *byte == b'-'))
    .then_some(text)
}

text!(
    /// A profile's name as `access.toml` takes it: a built-in one (`owner`, `chat`, …) or the
    /// person's own.
    ProfileName,
    "a profile name",
    key_name
);

text!(
    /// A device: one credential the daemon knows (`access.toml`), `local`, a program's, or a
    /// browser's `web-<hex>`.
    DeviceId,
    "a device id",
    key_name
);

/// The device of the person at this machine: whoever holds the Unix socket or runs `acp`.
pub const LOCAL_DEVICE: &str = "local";

impl DeviceId {
    /// [`LOCAL_DEVICE`].
    #[must_use]
    pub fn local() -> Self {
        Self(LOCAL_DEVICE.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_harness_id_is_lowercase_letters_digits_and_dashes_from_a_letter() {
        for good in ["my-agent", "agent", "a", "x1-2", &"a".repeat(65)] {
            assert!(HarnessId::try_from(good.to_owned()).is_ok(), "{good}");
        }
        for bad in ["", "-x", "1x", "Agent", "a b", "a/b", "a_b"] {
            assert!(HarnessId::try_from(bad.to_owned()).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_local_device_is_a_device_id() {
        assert_eq!(
            DeviceId::try_from(LOCAL_DEVICE.to_owned()).unwrap(),
            DeviceId::local()
        );
    }

    #[test]
    fn a_harness_id_reads_and_writes_as_a_plain_string() {
        let id: HarnessId = serde_json::from_str("\"agent\"").unwrap();
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"agent\"");
        assert!(serde_json::from_str::<HarnessId>("\"Agent\"").is_err());
    }

    #[test]
    fn a_profile_name_starts_with_a_letter_or_digit_and_has_at_most_64() {
        for good in ["chat", "0", "a_b-c", &"a".repeat(64)] {
            assert!(ProfileName::try_from(good.to_owned()).is_ok(), "{good}");
        }
        for bad in ["", "_a", "A", &"a".repeat(65)] {
            assert!(ProfileName::try_from(bad.to_owned()).is_err(), "{bad}");
        }
    }
}
