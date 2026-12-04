//! How a harness says how much of its plan's windows is used, as data in its definition (D1, S8):
//! where its word sits (in the `_meta` it sends while it works, or in the answer of its own
//! program asked over stdio), how its windows are named in it (one name at a path, or an object
//! keyed by window names), and how use and reset are said. The core reads fields by path and never
//! names a harness; nothing here reads a credential, a keychain, an auth file or an endpoint.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::checked_text;
use crate::definition::Argv;
use crate::rules::{Bounded, FieldPath, PathPart};
use crate::text::{TextError, present, within};

checked_text!(
    /// A window's id as the daemon names it (`usageWindowSchema`): `[a-z][a-z0-9_]*`.
    WindowId,
    "a window id",
    |text| text.as_bytes().split_first().is_some_and(|(first, rest)| {
        first.is_ascii_lowercase()
            && rest
                .iter()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
    })
);

checked_text!(
    /// A window's name as the harness names it: 1 to 80 characters.
    WindowName,
    "a window name of 1 to 80 characters",
    |text| within(text, 1, 80)
);

checked_text!(
    /// A label a person reads: at least one character.
    Label,
    "a label",
    |text| !text.is_empty()
);

checked_text!(
    /// A JSON-RPC method a harness's program is asked: 1 to 200 characters.
    MethodName,
    "a method name of 1 to 200 characters",
    |text| within(text, 1, 200)
);

/// A [`FieldPath`] whose first key is `root`; any other is refused with `what`.
fn rooted(path: FieldPath, root: &str, what: &'static str) -> Result<FieldPath, TextError> {
    match path.items().first() {
        Some(first) if first.as_str() == root => Ok(path),
        Some(_) | None => Err(TextError {
            what,
            value: path
                .items()
                .iter()
                .map(PathPart::as_str)
                .collect::<Vec<_>>()
                .join("."),
        }),
    }
}

/// Where a harness's word on its usage sits in what it sends: a [`FieldPath`] that begins with
/// `_meta`, the one part of an update the daemon reads it from (D4). Any other place is refused
/// when read, so rules that could never be read fail loudly rather than give no usage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "FieldPath", into = "FieldPath")]
pub struct MetaPath(FieldPath);

/// Where the word sits in the answer of a harness's program: a [`FieldPath`] that begins with
/// `result`, the answer's own part (an error answer holds no word).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "FieldPath", into = "FieldPath")]
pub struct Answer(FieldPath);

macro_rules! rooted_path {
    ($name:ident, $root:literal, $what:literal) => {
        impl $name {
            /// The keys after the first, in order; none when the word is the first key's value.
            #[must_use]
            pub fn inside(&self) -> &[PathPart] {
                self.0.items().get(1..).unwrap_or_default()
            }
        }

        impl TryFrom<FieldPath> for $name {
            type Error = TextError;

            fn try_from(path: FieldPath) -> Result<Self, Self::Error> {
                rooted(path, $root, $what).map(Self)
            }
        }

        impl From<$name> for FieldPath {
            fn from(path: $name) -> Self {
                path.0
            }
        }
    };
}

rooted_path!(MetaPath, "_meta", "a path that begins with _meta");
rooted_path!(
    Answer,
    "result",
    "a path that begins with result (the word is in the answer)"
);

/// Out of what a window's use is said: a fraction or a percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "u8")]
pub enum UsedOf {
    /// Use from 0 to 1.
    One,
    /// Use from 0 to 100.
    Hundred,
}

impl TryFrom<f64> for UsedOf {
    type Error = TextError;

    fn try_from(number: f64) -> Result<Self, Self::Error> {
        // Exactly 1 or 100, as zod's literals take them (an integer or the same float).
        if number.to_bits() == 1.0_f64.to_bits() {
            Ok(Self::One)
        } else if number.to_bits() == 100.0_f64.to_bits() {
            Ok(Self::Hundred)
        } else {
            Err(TextError {
                what: "1 or 100",
                value: number.to_string(),
            })
        }
    }
}

impl From<UsedOf> for u8 {
    fn from(of: UsedOf) -> Self {
        match of {
            UsedOf::One => 1,
            UsedOf::Hundred => 100,
        }
    }
}

/// The unit of a window's reset moment, since the epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResetsIn {
    /// Seconds since the epoch.
    Seconds,
    /// Milliseconds since the epoch.
    Milliseconds,
}

/// A harness's window as the daemon names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    /// The daemon's id of the window.
    pub id: WindowId,
    /// What a person reads.
    pub label: Label,
}

/// One message to a harness's program, in order: a request, whose answer is waited for, or a
/// notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskCall {
    /// Its method.
    pub method: MethodName,
    /// Its params, as written.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub params: Option<Map<String, Value>>,
    /// Whether it is a notification (no answer waited for).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notification: bool,
}

/// The harness's own program asked for its usage over stdio, one JSON-RPC message a line: its
/// literal argv (S3) and the messages sent in order. The word is in the answer to the last one,
/// which is a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, try_from = "AskWritten", into = "AskWritten")]
pub struct Ask {
    command: Argv,
    calls: Bounded<AskCall, 1, 8>,
}

impl Ask {
    /// The program's argv, the command first: an absolute path or a bare name looked up on PATH.
    #[must_use]
    pub const fn command(&self) -> &Argv {
        &self.command
    }

    /// The messages, in order, the last a request.
    #[must_use]
    pub fn calls(&self) -> &[AskCall] {
        self.calls.items()
    }
}

/// An [`Ask`] as written, before its last message is checked to be a request.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AskWritten {
    command: Argv,
    calls: Bounded<AskCall, 1, 8>,
}

impl TryFrom<AskWritten> for Ask {
    type Error = TextError;

    fn try_from(written: AskWritten) -> Result<Self, Self::Error> {
        match written.calls.items().last() {
            Some(last) if !last.notification => Ok(Self {
                command: written.command,
                calls: written.calls,
            }),
            Some(_) | None => Err(TextError {
                what: "calls whose last one is a request, whose answer holds the word",
                value: "a notification".to_owned(),
            }),
        }
    }
}

impl From<Ask> for AskWritten {
    fn from(ask: Ask) -> Self {
        Self {
            command: ask.command,
            calls: ask.calls,
        }
    }
}

/// Where the harness's word comes from, and where in it the windows are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The `_meta` of its `session/update`s and answers, at this path.
    Stream(MetaPath),
    /// The answer of its own program, at this path inside it.
    Ask(Ask, Answer),
}

/// How the word names its windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Names {
    /// One window per word, named at this path inside it; `used` and `resets` inside the word.
    One(FieldPath),
    /// Any number: the object at this path inside the word, keyed by window names, each value
    /// holding that window's `used` and `resets`.
    Each(FieldPath),
}

/// How a harness says how much of its plan's windows is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub struct LimitRules {
    /// Where the word comes from and sits.
    pub source: Source,
    /// How it names its windows.
    pub names: Names,
    /// Inside a window's word: how much is used, out of `used_of`.
    pub used: FieldPath,
    /// Out of what `used` is said.
    pub used_of: UsedOf,
    /// Inside a window's word: when the window resets.
    pub resets: Option<FieldPath>,
    /// The unit `resets` is in.
    pub resets_in: Option<ResetsIn>,
    /// The harness's window names, as the daemon's windows. A name not here is not read.
    pub windows: BTreeMap<WindowName, Window>,
}

/// [`LimitRules`] as written: `window` or `each`, and `ask` with an `at` in its answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Written {
    at: FieldPath,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    window: Option<FieldPath>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    each: Option<FieldPath>,
    used: FieldPath,
    used_of: UsedOf,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    resets: Option<FieldPath>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    resets_in: Option<ResetsIn>,
    windows: BTreeMap<WindowName, Window>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    ask: Option<Ask>,
}

impl TryFrom<Written> for LimitRules {
    type Error = TextError;

    fn try_from(written: Written) -> Result<Self, Self::Error> {
        let names = match (written.window, written.each) {
            (Some(window), None) => Names::One(window),
            (None, Some(each)) => Names::Each(each),
            (Some(_), Some(_)) | (None, None) => {
                return Err(TextError {
                    what: "exactly one of window and each",
                    value: "limits".to_owned(),
                });
            }
        };
        let source = match written.ask {
            None => Source::Stream(MetaPath::try_from(written.at)?),
            Some(ask) => Source::Ask(ask, Answer::try_from(written.at)?),
        };
        Ok(Self {
            source,
            names,
            used: written.used,
            used_of: written.used_of,
            resets: written.resets,
            resets_in: written.resets_in,
            windows: written.windows,
        })
    }
}

impl From<LimitRules> for Written {
    fn from(rules: LimitRules) -> Self {
        let (window, each) = match rules.names {
            Names::One(window) => (Some(window), None),
            Names::Each(each) => (None, Some(each)),
        };
        let (at, ask) = match rules.source {
            Source::Stream(at) => (at.into(), None),
            Source::Ask(ask, at) => (at.into(), Some(ask)),
        };
        Self {
            at,
            window,
            each,
            used: rules.used,
            used_of: rules.used_of,
            resets: rules.resets,
            resets_in: rules.resets_in,
            windows: rules.windows,
            ask,
        }
    }
}
