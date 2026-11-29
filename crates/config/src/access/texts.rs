//! The texts and numbers `access.toml` is made of, each taking exactly what its zod rule takes.

use localixd_harness::checked_text;
use localixd_harness::text::{TextError, within};
use serde::{Deserialize, Serialize};

checked_text!(
    /// A profile's name as `access.toml` takes it: `[a-z][a-z0-9-]{0,31}`.
    AccessProfile,
    "a profile name",
    |text| text.as_bytes().split_first().is_some_and(|(first, rest)| {
        first.is_ascii_lowercase()
            && rest.len() <= 31
            && rest
                .iter()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
    })
);

checked_text!(
    /// A folder the scoped capabilities count in: absolute, or under the home with `~/`; 1 to
    /// 4096 characters.
    Folder,
    "a folder of 1 to 4096 characters",
    |text| within(text, 1, 4096)
);

checked_text!(
    /// What a person calls a device: 1 to 80 characters.
    DeviceName,
    "a device name of 1 to 80 characters",
    |text| within(text, 1, 80)
);

/// How long an asked call waits for the owner, in whole seconds from 5 to 3600.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "u16")]
pub struct AskTimeout(u16);

impl AskTimeout {
    /// The seconds.
    #[must_use]
    pub fn seconds(self) -> u16 {
        self.0
    }
}

impl TryFrom<f64> for AskTimeout {
    type Error = TextError;

    /// A whole number of seconds, as zod's `number().int()` takes it from TOML (`60` or `60.0`).
    fn try_from(seconds: f64) -> Result<Self, Self::Error> {
        // Exactly one of the whole numbers, compared bit for bit (no float cast, no rounding).
        (5..=3600_u16)
            .find(|whole| f64::from(*whole).to_bits() == seconds.to_bits())
            .map(Self)
            .ok_or_else(|| TextError {
                what: "whole seconds from 5 to 3600",
                value: seconds.to_string(),
            })
    }
}

impl From<AskTimeout> for u16 {
    fn from(timeout: AskTimeout) -> Self {
        timeout.0
    }
}
