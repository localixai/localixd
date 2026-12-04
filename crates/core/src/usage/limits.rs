//! How a harness says how much of its plan's windows is used: its definition's `limits` as the
//! core takes them (plain data the composition root makes from the definition, R2: the core names
//! no crate but `contracts`), and the reading of one word of it, from the `_meta` an update or an
//! answer carries or from the answer of the harness's own program ([`Ask`]). A word names one
//! window or holds many keyed by name ([`WindowAt`]). The core reads a field by path and never
//! names a harness (D1).

use std::collections::BTreeMap;

use localixd_contracts::ext::usage::{UsageWindow, WindowId};
use localixd_contracts::time::Timestamp;
use localixd_contracts::wire::{Meta, Percent};
use serde_json::Value;

use crate::io::Ask;

/// Keys from one object into the objects inside it, in order.
pub type Path = Vec<String>;

/// Out of what a window's use is said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsedOf {
    /// Use from 0 to 1.
    One,
    /// Use from 0 to 100.
    Hundred,
}

/// The unit of a reset moment, since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetsIn {
    /// Seconds.
    Seconds,
    /// Milliseconds.
    Milliseconds,
}

/// Where in a word a window's reset moment is, and in what unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resets {
    /// Inside the word: where the moment is.
    pub at: Path,
    /// Its unit.
    pub unit: ResetsIn,
}

/// A harness's window as the daemon names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// The daemon's id of the window.
    pub id: WindowId,
    /// What a person reads.
    pub label: String,
}

/// How a word names its windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowAt {
    /// One window: its name at this path inside the word, its use and reset inside the word.
    One(Path),
    /// Any number: the object at this path inside the word (empty: the word itself), keyed by
    /// window names, each value holding its window's use and reset.
    Each(Path),
}

/// How one harness says how much of its windows is used: inside the `_meta` of what it sends (a
/// `session/update`'s update, or an answer's result), or, with [`Limits::ask`], inside the answer
/// of its own program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Inside that `_meta`, or the answer's `result`: where the word sits (empty: all of it).
    pub at: Path,
    /// How the word names its windows.
    pub window: WindowAt,
    /// Inside a window's word: how much is used, out of `used_of`.
    pub used: Path,
    /// Out of what `used` is said.
    pub used_of: UsedOf,
    /// Inside a window's word: when the window resets, if the harness says.
    pub resets: Option<Resets>,
    /// The harness's window names, each as the daemon's window. A name not here is not read.
    pub windows: BTreeMap<String, Named>,
    /// The harness's program to ask: then the word is in its answer, and the stream is not read.
    pub ask: Option<Ask>,
}

impl Limits {
    /// The windows one `_meta` (or one answer's `result`) speaks of, seen at `wall_ms`, in the
    /// order the word holds them; none when it holds no word. A window is read when the rules
    /// name it and its use is a number. A use past the window's whole is all of it (and below
    /// nothing, none of it). A reset that is not a whole number of its unit at or after the
    /// epoch, or is past the year 9999, is left unsaid; the window is still read.
    #[must_use]
    pub fn read(&self, meta: &Meta, wall_ms: u64) -> Vec<UsageWindow> {
        let word = if self.at.is_empty() {
            Some(meta)
        } else {
            field(meta, &self.at).and_then(Value::as_object)
        };
        let Some(word) = word else {
            return Vec::new();
        };
        match &self.window {
            WindowAt::One(name) => field(word, name)
                .and_then(Value::as_str)
                .and_then(|name| self.window(name, word, wall_ms))
                .into_iter()
                .collect(),
            WindowAt::Each(at) => {
                let each = if at.is_empty() {
                    Some(word)
                } else {
                    field(word, at).and_then(Value::as_object)
                };
                each.into_iter()
                    .flatten()
                    .filter_map(|(name, said)| self.window(name, said.as_object()?, wall_ms))
                    .collect()
            }
        }
    }

    /// The window `name` as `word` says it, when the rules name it and its use is a number.
    fn window(&self, name: &str, word: &Meta, wall_ms: u64) -> Option<UsageWindow> {
        let named = self.windows.get(name)?;
        let used = field(word, &self.used)?.as_f64()?;
        let percent = match self.used_of {
            UsedOf::One => used * 100.0,
            UsedOf::Hundred => used,
        };
        let used_percent = Percent::try_from(percent.clamp(0.0, 100.0)).ok()?;
        let resets_at = self.resets.as_ref().and_then(|resets| {
            let moment = field(word, &resets.at)?.as_u64()?;
            let millis = match resets.unit {
                ResetsIn::Seconds => moment.checked_mul(1_000)?,
                ResetsIn::Milliseconds => moment,
            };
            Timestamp::from_unix_millis(millis)
        });
        Some(UsageWindow {
            id: named.id.clone(),
            label: named.label.clone(),
            used_percent,
            resets_at,
            seen_at: Timestamp::from_unix_millis(wall_ms),
        })
    }
}

/// The value at `path` inside `object`, object key by object key; none for an empty path or one
/// that leaves objects before its end.
fn field<'v>(object: &'v Meta, path: &[String]) -> Option<&'v Value> {
    let (first, rest) = path.split_first()?;
    rest.iter()
        .try_fold(object.get(first)?, |value, key| value.as_object()?.get(key))
}
