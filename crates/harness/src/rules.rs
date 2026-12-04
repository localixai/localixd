//! How a harness's updates say what the core reads by path, as data in its definition (D1): its
//! subagents' work here, and how much of a plan window is used in [`crate::limits`] (re-exported
//! here, where the definition takes them). The core reads a field by path and never names a
//! harness.

use serde::{Deserialize, Serialize};

use crate::checked_text;
use crate::text::{TextError, present, within};

pub use crate::limits::{
    Answer, Ask, AskCall, Label, LimitRules, MetaPath, MethodName, Names, ResetsIn, Source, UsedOf,
    Window, WindowId, WindowName,
};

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
