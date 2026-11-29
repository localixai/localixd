//! The texts a definition is made of, each taking exactly what its zod rule takes.

use serde::{Deserialize, Serialize};

use crate::checked_text;
use crate::text::{TextError, upper_name, within};
use crate::url;

checked_text!(
    /// A harness's name as a person reads it: 1 to 80 characters.
    Name,
    "a name of 1 to 80 characters",
    |text| within(text, 1, 80)
);

checked_text!(
    /// What a harness is, in a sentence: at most 400 characters.
    Description,
    "a description of at most 400 characters",
    |text| within(text, 0, 400)
);

checked_text!(
    /// A harness's icon: an SVG of at most 16384 characters (whether it is a plain drawing is
    /// the configuration's check, S5).
    Icon,
    "an icon of at most 16384 characters",
    |text| within(text, 0, 16_384)
);

checked_text!(
    /// One argument of a harness's argv: at least one character.
    Arg,
    "a non-empty argument",
    |text| !text.is_empty()
);

checked_text!(
    /// An environment variable's name, as `env` and `bind` set it: `[A-Z_][A-Z0-9_]*`.
    EnvName,
    "an environment variable name",
    |text| upper_name(text, |byte| byte.is_ascii_uppercase() || byte == b'_')
);

checked_text!(
    /// A name of the daemon's environment a harness may see, or a prefix of names with a
    /// trailing `*`.
    EnvPattern,
    "an environment variable name or prefix",
    |text| upper_name(text.strip_suffix('*').unwrap_or(text), |byte| {
        byte.is_ascii_uppercase() || byte == b'_'
    })
);

checked_text!(
    /// The variable a harness's sessions folder may be named by: `[A-Z][A-Z0-9_]*`.
    FolderVariable,
    "an environment variable name",
    |text| upper_name(text, |byte| byte.is_ascii_uppercase())
);

checked_text!(
    /// A text of at least one character.
    Filled,
    "a non-empty text",
    |text| !text.is_empty()
);

checked_text!(
    /// A line a person may copy (an install or upgrade command): 1 to 400 characters.
    Line,
    "a line of 1 to 400 characters",
    |text| within(text, 1, 400)
);

checked_text!(
    /// A version as `major.minor.patch`, ASCII digits.
    Version,
    "a version such as 1.2.3",
    |text| {
        let parts: Vec<&str> = text.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    }
);

checked_text!(
    /// A value of a harness's `mode` option: 1 to 200 characters.
    Mode,
    "a mode of 1 to 200 characters",
    |text| within(text, 1, 200)
);

/// A page that says more, as zod's `url({ protocol: /^https$/ }).max(2000)` takes it: an
/// `https` URL, kept trimmed and without tabs or line breaks, as zod returns it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct HttpsUrl(String);

impl HttpsUrl {
    /// The address.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for HttpsUrl {
    type Error = TextError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let kept: String = text
            .trim()
            .chars()
            .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
            .collect();
        let https = url::parse(text.trim()).is_some_and(|url| url.scheme == "https");
        if https && within(&kept, 0, 2000) {
            Ok(Self(kept))
        } else {
            Err(TextError {
                what: "an https address",
                value: text,
            })
        }
    }
}

impl From<HttpsUrl> for String {
    fn from(url: HttpsUrl) -> Self {
        url.0
    }
}
