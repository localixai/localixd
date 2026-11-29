//! How a harness's updates say what the core reads by path, as data in its definition (D1): its
//! subagents' work and how much of a plan window is used. The core reads a field by path and never
//! names a harness.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::checked_text;
use crate::text::{TextError, present, within};

checked_text!(
    /// One key of a field's path: 1 to 80 characters.
    PathPart,
    "a field name of 1 to 80 characters",
    |text| within(text, 1, 80)
);

checked_text!(
    /// A value a field is matched against: 1 to 200 characters.
    MatchValue,
    "a value of 1 to 200 characters",
    |text| within(text, 1, 200)
);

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

/// A list of `MIN` to `MAX` items: zod's `array().min(MIN).max(MAX)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<T>", into = "Vec<T>")]
pub struct Bounded<T: Clone, const MIN: usize, const MAX: usize>(Vec<T>);

impl<T: Clone, const MIN: usize, const MAX: usize> Bounded<T, MIN, MAX> {
    /// The items, in order.
    #[must_use]
    pub fn items(&self) -> &[T] {
        &self.0
    }
}

impl<T: Clone, const MIN: usize, const MAX: usize> TryFrom<Vec<T>> for Bounded<T, MIN, MAX> {
    type Error = TextError;

    fn try_from(items: Vec<T>) -> Result<Self, Self::Error> {
        if (MIN..=MAX).contains(&items.len()) {
            Ok(Self(items))
        } else {
            Err(TextError {
                what: "a list of the length its field takes",
                value: format!("{} items, not {MIN} to {MAX}", items.len()),
            })
        }
    }
}

impl<T: Clone, const MIN: usize, const MAX: usize> From<Bounded<T, MIN, MAX>> for Vec<T> {
    fn from(list: Bounded<T, MIN, MAX>) -> Self {
        list.0
    }
}

/// Where a field of a `session/update` sits, from the update itself: 1 to 8 keys.
pub type FieldPath = Bounded<PathPart, 1, 8>;

/// Where a harness's word on its usage sits: a [`FieldPath`] that begins with `_meta`, the one
/// part of an update the daemon reads it from (D4). Any other place is refused when read, so
/// rules that could never be read fail loudly rather than give no usage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "FieldPath", into = "FieldPath")]
pub struct MetaPath(FieldPath);

impl MetaPath {
    /// The keys inside `_meta`, the first one first; none when the word is `_meta` itself.
    #[must_use]
    pub fn inside(&self) -> &[PathPart] {
        self.0.items().get(1..).unwrap_or_default()
    }
}

impl TryFrom<FieldPath> for MetaPath {
    type Error = TextError;

    fn try_from(path: FieldPath) -> Result<Self, Self::Error> {
        match path.items().first() {
            Some(first) if first.as_str() == "_meta" => Ok(Self(path)),
            Some(_) | None => Err(TextError {
                what: "a path that begins with _meta",
                value: path
                    .items()
                    .iter()
                    .map(PathPart::as_str)
                    .collect::<Vec<_>>()
                    .join("."),
            }),
        }
    }
}

impl From<MetaPath> for FieldPath {
    fn from(path: MetaPath) -> Self {
        path.0
    }
}

/// Updates whose field at `field` is one of `is`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Match {
    /// Where the field is.
    pub field: FieldPath,
    /// The values that match: 1 to 16.
    pub is: Bounded<MatchValue, 1, 16>,
}

/// A tool call that launches a subagent; `name` is where its type is, if anywhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Launch {
    /// Where the field is.
    pub field: FieldPath,
    /// The values that match.
    pub is: Bounded<MatchValue, 1, 16>,
    /// Where the subagent's type is.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub name: Option<FieldPath>,
}

/// A subagent's call that hands its report back; `text` is where the report is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// Where the field is.
    pub field: FieldPath,
    /// The values that match.
    pub is: Bounded<MatchValue, 1, 16>,
    /// Where the report's text is.
    pub text: FieldPath,
}

/// How a harness that runs subagents inside its session says which call launched one and which
/// calls are its work (`ai.localix/subagent`, D4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentRules {
    /// The id of the tool call whose subagent made an update.
    pub parent: FieldPath,
    /// A tool call that launches a subagent.
    pub launch: Launch,
    /// A call that hands a subagent's report back.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub report: Option<Report>,
    /// A launching call's update that says its subagent went on in the background.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub background: Option<Match>,
}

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

/// How a harness says, while it works, how much of one of its plan's windows is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LimitRules {
    /// Where in a `session/update` or an answer the harness's word on one window sits: inside
    /// its `_meta`.
    pub at: MetaPath,
    /// Inside it: the window's name.
    pub window: FieldPath,
    /// Inside it: how much is used, out of `used_of`.
    pub used: FieldPath,
    /// Out of what `used` is said.
    pub used_of: UsedOf,
    /// Inside it: when the window resets.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub resets: Option<FieldPath>,
    /// The unit `resets` is in.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub resets_in: Option<ResetsIn>,
    /// The harness's window names, as the daemon's windows.
    pub windows: BTreeMap<WindowName, Window>,
}
