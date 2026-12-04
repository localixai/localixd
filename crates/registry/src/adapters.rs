//! The registry's agents that are an ACP adapter for a command-line agent installed on its own:
//! the adapter is its own download, so detection never finds it, while the agent it speaks for
//! is on PATH. Which entry adapts which command the registry does not say, so it is data, the
//! one list of `data/adapters.json` (AGENTS.md D1), read here and nowhere else; no branch names
//! an agent. The shell adds an adapter whose command it finds and that is not here yet, as its
//! own instructions install it: its npm package, globally, at the version the registry lists
//! ([`spec`]). Detection then finds it on PATH as the registry's entry, so a person who has the
//! agent starts with its harness ready.
//!
//! An adapter's entry also carries what the daemon reads of that harness by path, which the
//! registry does not say either: its `limits` (where it says its plan's usage, S8) and its
//! `subagents`. [`ruled`] gives them to the installed or found definition of that id when the
//! definition has none of its own; a person's `harnesses.toml` still changes or replaces them.
//!
//! It also gives an adapter's `bind`: the variable that points the adapter at the agent the person
//! installed and signed in to, which the adapter runs in place of its own copy. That copy is a
//! build per platform npm installs beside it, and on Android npm installs none (Node names the
//! system `android`, which no build names), so an adapter left to it has nothing to start there.

use std::collections::BTreeMap;

use localixd_harness::definition::{EnvName, Filled, HarnessDefinition};
use localixd_harness::rules::{LimitRules, SubagentRules};
use serde::Deserialize;

use crate::entry::Entry;

/// The list as built in.
const BUILT_IN: &str = include_str!("../data/adapters.json");

/// A registry entry that is an adapter, and the command that says its agent is installed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adapter {
    /// The registry's id of the adapter.
    pub harness: String,
    /// The agent's own command, a bare name looked for on PATH.
    pub command: String,
    /// The adapter's npm package, unversioned (`@scope/name` or `name`).
    pub package: String,
    /// Where it says its plan's usage, when it does.
    #[serde(default)]
    pub limits: Option<LimitRules>,
    /// How it marks its subagents' work, when it runs them in its session.
    #[serde(default)]
    pub subagents: Option<SubagentRules>,
    /// The variables that get the path of a command on PATH: the agent the person installed,
    /// which the adapter runs in place of its own copy.
    #[serde(default)]
    pub bind: Option<BTreeMap<EnvName, Filled>>,
}

/// `definitions`, each given the `limits`, `subagents` and `bind` of the adapter of its id in
/// `adapters` where it has none of its own.
#[must_use]
pub fn ruled(adapters: &[Adapter], definitions: &[HarnessDefinition]) -> Vec<HarnessDefinition> {
    definitions
        .iter()
        .map(|definition| {
            let mut definition = definition.clone();
            let id = definition.id.as_str();
            if let Some(adapter) = adapters.iter().find(|adapter| adapter.harness == id) {
                if definition.limits.is_none() {
                    definition.limits.clone_from(&adapter.limits);
                }
                if definition.subagents.is_none() {
                    definition.subagents.clone_from(&adapter.subagents);
                }
                if definition.bind.is_none() {
                    definition.bind.clone_from(&adapter.bind);
                }
            }
            definition
        })
        .collect()
}

/// The built-in list; a damaged one is no list (its test keeps it whole).
#[must_use]
pub fn built_in() -> Vec<Adapter> {
    parse(BUILT_IN).unwrap_or_default()
}

/// A list read from JSON; none when it is not one, or a command is not a bare name.
#[must_use]
pub fn parse(text: &str) -> Option<Vec<Adapter>> {
    let list: Vec<Adapter> = serde_json::from_str(text).ok()?;
    let bare = |command: &str| !command.is_empty() && !command.contains('/');
    let package = |name: &str| !name.is_empty() && !name.contains(['@', ' ']) || scoped(name);
    list.iter()
        .all(|adapter| {
            !adapter.harness.is_empty() && bare(&adapter.command) && package(&adapter.package)
        })
        .then_some(list)
}

/// Whether `name` is `@scope/name`, with no version.
fn scoped(name: &str) -> bool {
    name.strip_prefix('@')
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(scope, base)| {
            !scope.is_empty() && !base.is_empty() && !base.contains(['@', '/', ' '])
        })
}

/// What npm installs for `adapter`: its package at the version `entry`, its registry entry,
/// lists, so the adapter is the one the registry vouches for.
#[must_use]
pub fn spec(adapter: &Adapter, entry: &Entry) -> String {
    format!("{}@{}", adapter.package, entry.version.as_str())
}

/// What is here of a harness an adapter could be.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Here {
    /// The version of the adapter's npm package its command runs from, when it runs from one:
    /// an adapter installed so is kept at the registry's version.
    pub package: Option<String>,
}

/// What to do for an adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job<'a> {
    /// Install it: its agent is on PATH, and no harness of its id is here.
    Install(&'a Adapter, &'a Entry),
    /// Install the registry's version over the one its npm package is at.
    Upgrade(&'a Adapter, &'a Entry),
}

impl<'a> Job<'a> {
    /// The adapter.
    #[must_use]
    pub const fn adapter(&self) -> &'a Adapter {
        match self {
            Self::Install(adapter, _) | Self::Upgrade(adapter, _) => adapter,
        }
    }

    /// Its registry entry.
    #[must_use]
    pub const fn entry(&self) -> &'a Entry {
        match self {
            Self::Install(_, entry) | Self::Upgrade(_, entry) => entry,
        }
    }
}

/// What to do now, in the list's order: for each adapter the registry lists whose agent
/// `on_path` finds, an install when no harness of its id is `here`, an upgrade when its npm
/// package is at another version than the registry's, else nothing.
#[must_use]
pub fn plan<'a>(
    adapters: &'a [Adapter],
    entries: &'a [Entry],
    here: &BTreeMap<String, Here>,
    on_path: impl Fn(&str) -> bool,
) -> Vec<Job<'a>> {
    adapters
        .iter()
        .filter_map(|adapter| {
            let entry = entries.iter().find(|entry| entry.id == adapter.harness)?;
            let job = match here.get(&adapter.harness) {
                None => Job::Install(adapter, entry),
                Some(Here { package: Some(at) }) if at != entry.version.as_str() => {
                    Job::Upgrade(adapter, entry)
                }
                Some(_) => return None,
            };
            on_path(&adapter.command).then_some(job)
        })
        .collect()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    use super::{BUILT_IN, built_in, parse};

    #[test]
    fn the_built_in_list_reads_whole() {
        let list = built_in();
        assert_ne!(list.len(), 0);
        assert_eq!(parse(BUILT_IN).map(|list| list.len()), Some(list.len()));
        // Every entry with rules in the text kept them: a rule that did not read would be no list.
        let ruled = BUILT_IN.matches("\"limits\"").count();
        assert_eq!(list.iter().filter(|a| a.limits.is_some()).count(), ruled);
        let marked = BUILT_IN.matches("\"subagents\"").count();
        assert_eq!(
            list.iter().filter(|a| a.subagents.is_some()).count(),
            marked
        );
        let bound = BUILT_IN.matches("\"bind\"").count();
        assert_ne!(bound, 0);
        assert_eq!(list.iter().filter(|a| a.bind.is_some()).count(), bound);
    }

    #[test]
    fn a_definition_of_an_adapters_id_takes_its_rules_where_it_has_none() {
        let definition = |id: &str, own: bool| {
            let mut value = serde_json::json!({ "id": id, "name": id, "argv": [id] });
            if own {
                value["limits"] = serde_json::json!({
                    "at": ["_meta", "own"], "window": ["w"], "used": ["u"], "usedOf": 100,
                    "windows": {},
                });
            }
            serde_json::from_value::<super::HarnessDefinition>(value).unwrap()
        };
        let list = built_in();
        let given = [
            definition("claude-acp", false),
            definition("claude-acp", true),
            definition("someone-else", false),
        ];
        let ruled = super::ruled(&list, &given);
        assert!(ruled[0].limits.is_some() && ruled[0].subagents.is_some());
        assert_eq!(ruled[1].limits, given[1].limits, "its own are kept");
        assert!(
            ruled[1].subagents.is_some(),
            "what it does not say is given"
        );
        assert_eq!(ruled[2], given[2]);
    }

    #[test]
    fn an_adapter_is_bound_to_the_persons_agent_unless_its_definition_binds() {
        let definition = |id: &str, bind: Option<serde_json::Value>| {
            let mut value = serde_json::json!({ "id": id, "name": id, "argv": [id] });
            if let Some(bind) = bind {
                value["bind"] = bind;
            }
            serde_json::from_value::<super::HarnessDefinition>(value).unwrap()
        };
        let given = [
            definition("claude-acp", None),
            definition("claude-acp", Some(serde_json::json!({ "OWN": "own" }))),
            definition("someone-else", None),
        ];
        let ruled = super::ruled(&built_in(), &given);
        let bound = serde_json::to_value(&ruled[0].bind).unwrap();
        assert_eq!(
            bound,
            serde_json::json!({ "CLAUDE_CODE_EXECUTABLE": "claude" })
        );
        assert_eq!(ruled[1].bind, given[1].bind, "its own are kept");
        assert_eq!(ruled[2], given[2]);
    }

    #[test]
    fn a_command_with_a_path_or_an_empty_id_is_no_list() {
        let one = |harness: &str, command: &str, package: &str| {
            format!(r#"[{{"harness":"{harness}","command":"{command}","package":"{package}"}}]"#)
        };
        assert!(parse(&one("a-acp", "a", "a-acp")).is_some());
        assert!(parse(&one("a-acp", "a", "@s/a-acp")).is_some());
        assert_eq!(parse(&one("a-acp", "/bin/a", "a-acp")), None);
        assert_eq!(parse(&one("", "a", "a-acp")), None);
        assert_eq!(parse(&one("a-acp", "a", "a-acp@1.0.0")), None);
        assert_eq!(parse(&one("a-acp", "a", "@s/a-acp@1.0.0")), None);
        assert_eq!(parse(&one("a-acp", "a", "@s")), None);
        assert_eq!(
            parse(r#"[{"harness":"a","command":"a","package":"a","x":1}]"#),
            None
        );
        assert_eq!(parse("{}"), None);
    }
}
