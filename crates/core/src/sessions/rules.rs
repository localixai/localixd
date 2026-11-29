//! What a harness's definition says the sessions read by path (D1): the values of its mode option
//! under which its agent acts without asking (`unguardedModes`, stamped `ai.localix/approvals`
//! on those values wherever the daemon presents the options) and how it marks its subagents' work
//! (`subagents`, read into `ai.localix/subagent`, `subagents.rs`). Plain data the composition
//! root makes from the definition (R2: the core names no crate but `contracts`), carried in
//! [`Boot::rules`](crate::Boot). The core never names a harness: a value matches or it does not.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::ids::HarnessId;
use localixd_contracts::meta::MetaKey;
use serde_json::{Map, Value};

use crate::usage::Path;

/// Updates whose field at `field` is one of `is`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// Where the field is, from the update itself (a first key `_meta` is its own `_meta`).
    pub field: Path,
    /// The values that match.
    pub is: Vec<String>,
}

/// How a harness that runs subagents inside its session marks their work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subagents {
    /// Where the id of the tool call whose subagent made an update is.
    pub parent: Path,
    /// A tool call that launches a subagent.
    pub launch: Match,
    /// Where the launched subagent's type is, if anywhere.
    pub name: Option<Path>,
    /// A call that hands a subagent's report back, and where its text is.
    pub report: Option<(Match, Path)>,
    /// A launching call's update that says its subagent went on in the background.
    pub background: Option<Match>,
}

/// One harness's rules the sessions follow.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    /// The values of its mode option under which its agent acts without asking.
    pub unguarded: BTreeSet<String>,
    /// How it marks its subagents' work; none when it does not.
    pub subagents: Option<Subagents>,
}

impl super::Sessions {
    /// Sessions that follow each harness's `rules` ([`Boot::rules`](crate::Boot)).
    #[must_use]
    pub fn ruled(mut self, rules: BTreeMap<HarnessId, Rules>) -> Self {
        self.rules = rules;
        self
    }
}

/// Whether `option` is a harness's mode choice: the select it marks `mode`, or one named so with
/// no category (as the model choice is found, `picker.rs`).
fn is_mode(option: &Value) -> bool {
    option["type"] == "select"
        && (option["category"] == "mode"
            || (option["category"].is_null() && option["configId"] == "mode"))
}

/// `options` as clients are shown them, with `ai.localix/approvals: false` on each value of a
/// mode option that is one of `unguarded`, in a group or not. A value's own `_meta` keys are kept
/// (they were cut to trace keys at the boundary, D4); a `_meta` that is not an object is replaced.
pub(crate) fn mark_unguarded(options: &mut [Value], unguarded: &BTreeSet<String>) {
    if unguarded.is_empty() {
        return;
    }
    for option in options.iter_mut().filter(|option| is_mode(option)) {
        let Some(entries) = option["options"].as_array_mut() else {
            continue;
        };
        for entry in entries {
            let grouped = entry.get("groupId").is_some();
            match entry["options"].as_array_mut() {
                Some(values) if grouped => {
                    for value in values {
                        mark(value, unguarded);
                    }
                }
                Some(_) | None => mark(entry, unguarded),
            }
        }
    }
}

/// One value marked when it is unguarded.
fn mark(value: &mut Value, unguarded: &BTreeSet<String>) {
    if !value["value"]
        .as_str()
        .is_some_and(|it| unguarded.contains(it))
    {
        return;
    }
    let Some(object) = value.as_object_mut() else {
        return;
    };
    let meta = object
        .entry("_meta")
        .or_insert_with(|| Value::Object(Map::new()));
    if !meta.is_object() {
        *meta = Value::Object(Map::new());
    }
    if let Some(meta) = meta.as_object_mut() {
        meta.insert(MetaKey::Approvals.as_str().to_owned(), Value::Bool(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn unguarded() -> BTreeSet<String> {
        BTreeSet::from(["yolo".to_owned()])
    }

    #[test]
    fn only_an_unguarded_value_of_a_mode_option_is_marked() {
        let mut options = vec![
            json!({ "configId": "mode", "type": "select", "category": "mode", "options": [
                { "value": "ask", "name": "Ask" },
                { "value": "yolo", "name": "Yolo", "_meta": { "traceparent": "t" } },
            ] }),
            json!({ "configId": "other", "type": "select", "options": [
                { "value": "yolo", "name": "Not a mode" },
            ] }),
        ];
        mark_unguarded(&mut options, &unguarded());
        assert_eq!(options[0]["options"][0].get("_meta"), None);
        assert_eq!(
            options[0]["options"][1]["_meta"],
            json!({ "traceparent": "t", "ai.localix/approvals": false })
        );
        assert_eq!(options[1]["options"][0].get("_meta"), None);
    }

    #[test]
    fn a_grouped_value_and_a_mode_named_without_category_are_marked() {
        let mut options = vec![json!({ "configId": "mode", "type": "select", "options": [
            { "groupId": "g", "name": "G", "options": [{ "value": "yolo", "name": "Yolo" }] },
        ] })];
        mark_unguarded(&mut options, &unguarded());
        assert_eq!(
            options[0]["options"][0]["options"][0]["_meta"]["ai.localix/approvals"],
            false
        );
    }
}
