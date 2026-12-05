//! The pieces every shape of the wire is built from, each taking exactly what the contract takes
//! (`tests/fixtures/ai.localix.schema.json`), so a value that parses is valid and a value the
//! contract refuses does not parse (api-parse-dont-validate). `tests/schema.rs` holds each to the
//! exported JSON Schema.

use serde::{Deserialize, Deserializer};

/// ACP's `_meta`: an open object, extension space on every message.
pub type Meta = serde_json::Map<String, serde_json::Value>;

/// The largest whole number a JavaScript number holds exactly (`Number.MAX_SAFE_INTEGER`): zod's
/// bound on every `int()`, so a reader in the browser never rounds one.
pub const MAX_SAFE: u64 = 9_007_199_254_740_991;

/// Why a value from the wire is not what its field takes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not {what}: {value}")]
pub struct WireError {
    /// What the field takes, in words (`"a cursor"`).
    pub what: &'static str,
    /// The value refused, as it was given.
    pub value: String,
}

impl WireError {
    pub(crate) fn new(what: &'static str, value: &impl std::fmt::Display) -> Self {
        Self {
            what,
            value: value.to_string(),
        }
    }
}

/// A text the wire carries that only some strings are: parsed once by `$check`, which answers the
/// text to keep (trimmed where the contract trims) or `None`.
macro_rules! text {
    ($(#[$doc:meta])* $name:ident, $what:literal, $check:expr) => {
        $(#[$doc])*
        #[derive(
            Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
        )]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// The text as the wire carries it.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = $crate::wire::WireError;

            fn try_from(text: String) -> Result<Self, Self::Error> {
                let check: fn(&str) -> Option<&str> = $check;
                match check(&text) {
                    Some(kept) if kept.len() == text.len() => Ok(Self(text)),
                    Some(kept) => Ok(Self(kept.to_owned())),
                    None => Err($crate::wire::WireError::new($what, &format!("{text:?}"))),
                }
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}
pub(crate) use text;

/// A text that is any string: a newtype only so that one id is never taken for another.
macro_rules! opaque {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(
            Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Wraps a text the daemon made or was given.
            #[must_use]
            pub fn new(text: String) -> Self {
                Self(text)
            }

            /// The text as the wire carries it.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}
pub(crate) use opaque;

pub mod base64;
mod number;
pub(crate) mod object;

pub use base64::Base64;
pub use number::{Count, False, NonNegative, Percent, SafeInt, True, Whole};
pub(crate) use object::objects;

/// How many characters a text has, as JSON Schema's `maxLength` counts them (code points).
pub(crate) fn chars_within(text: &str, min: usize, max: usize) -> bool {
    let count = text.chars().count();
    (min..=max).contains(&count)
}

fn non_empty(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

text!(
    /// A text of at least one character (zod's `string().min(1)`): a plugin's id, a profile a
    /// device row names.
    NonEmpty,
    "a non-empty text",
    non_empty
);

/// An optional field that, when present, must hold a value (`.optional()` in zod refuses `null`),
/// unlike serde's own `Option`, which reads `null` as absent. Used with `#[serde(default)]`, which
/// covers the field's absence.
///
/// # Errors
/// What the value's own type refuses, `null` included.
pub(crate) fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// A field that must be there and may be `null` (zod's `.nullable()`), unlike serde's own
/// `Option`, which reads a missing field as `None`.
///
/// # Errors
/// What the value's own type refuses.
pub(crate) fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}
