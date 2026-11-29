//! A harness definition's `unguardedModes` and `subagents` made into the core's own
//! [`Rules`] (R2: the core names no crate but `contracts`, so it cannot take `localixd-harness`'s
//! rules as they are): the same values and paths, as plain text.

use localixd_config::resolve::ResolvedHarness;
use localixd_core::sessions::{Match, Rules, Subagents};
use localixd_harness::rules::{self, PathPart, SubagentRules};

/// The core's [`Rules`] for one resolved harness; none when its definition says neither.
#[must_use]
pub fn rules(harness: &ResolvedHarness) -> Option<Rules> {
    let unguarded = harness
        .unguarded_modes
        .iter()
        .flatten()
        .map(|mode| mode.as_str().to_owned())
        .collect();
    let made = Rules {
        unguarded,
        subagents: harness.subagents.as_ref().map(subagents),
    };
    (made != Rules::default()).then_some(made)
}

/// The core's [`Subagents`] for a definition's `subagents`.
fn subagents(rules: &SubagentRules) -> Subagents {
    Subagents {
        parent: keys(rules.parent.items()),
        launch: matching(&rules.launch.field, &rules.launch.is),
        name: rules.launch.name.as_ref().map(|path| keys(path.items())),
        report: rules.report.as_ref().map(|report| {
            (
                matching(&report.field, &report.is),
                keys(report.text.items()),
            )
        }),
        background: rules
            .background
            .as_ref()
            .map(|background| matching(&background.field, &background.is)),
    }
}

/// A field and the values that match it, as plain text.
fn matching(field: &rules::FieldPath, is: &rules::Bounded<rules::MatchValue, 1, 16>) -> Match {
    Match {
        field: keys(field.items()),
        is: is
            .items()
            .iter()
            .map(|value| value.as_str().to_owned())
            .collect(),
    }
}

/// A path's keys as plain text.
fn keys(path: &[PathPart]) -> Vec<String> {
    path.iter().map(|key| key.as_str().to_owned()).collect()
}

#[cfg(test)]
mod tests {
    //! The rules as a definition writes them, made into the core's.

    use super::*;
    use serde_json::json;

    #[test]
    fn subagent_rules_keep_their_paths_and_values() {
        let rules: SubagentRules = serde_json::from_value(json!({
            "parent": ["_meta", "vendor", "parent"],
            "launch": { "field": ["rawInput", "tool"], "is": ["spawn"], "name": ["rawInput", "agent"] },
            "report": { "field": ["rawInput", "tool"], "is": ["report"], "text": ["rawInput", "text"] },
        }))
        .unwrap();
        let made = subagents(&rules);
        assert_eq!(made.parent, ["_meta", "vendor", "parent"]);
        assert_eq!(made.launch.is, ["spawn"]);
        assert_eq!(made.name.unwrap(), ["rawInput", "agent"]);
        assert_eq!(made.report.unwrap().1, ["rawInput", "text"]);
        assert_eq!(made.background, None);
    }
}
