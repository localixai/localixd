//! Resolving a harness on this machine.

use std::collections::BTreeMap;

use localixd_config::resolve::{HarnessState, Machine, older, resolve_harness};
use localixd_harness::definition::{HarnessDefinition, Version};
use serde_json::json;

use super::support::def;

/// A machine where `installed` commands are found in `/bin`, each saying its version.
fn machine(installed: &[(&str, &str)], env: &[(&str, &str)]) -> Machine {
    let mut all: BTreeMap<String, String> = [("PATH", "/bin"), ("HOME", "/home/me")]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    all.extend(env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
    let mut found = BTreeMap::new();
    let mut versions = BTreeMap::new();
    for (command, version) in installed {
        let path = format!("/bin/{command}");
        found.insert((*command).to_owned(), path.clone());
        versions.insert(
            (path, vec!["--version".to_owned()]),
            Version::try_from(*version).unwrap(),
        );
    }
    Machine {
        env: all,
        found,
        versions,
    }
}

fn claude() -> HarnessDefinition {
    def(json!({
        "id": "claude-code",
        "name": "Claude Code",
        "argv": ["node", "adapter.js"],
        "env": { "ADAPTER_LOG": "1" },
        "passEnv": ["ANTHROPIC_*"],
        "bind": { "CLAUDE_CODE_EXECUTABLE": "claude" },
        "requires": [{ "command": "claude", "versionArgs": ["--version"], "tested": "2.1.330" }],
    }))
}

fn state(definition: &HarnessDefinition, machine: &Machine) -> serde_json::Value {
    serde_json::to_value(resolve_harness(definition, machine).state).unwrap()
}

fn version(text: &str) -> Version {
    Version::try_from(text).unwrap()
}

#[test]
fn binds_the_installed_command_and_passes_only_the_environment_it_may_see() {
    let env = [
        ("ANTHROPIC_API_KEY", "a"),
        ("OPENAI_API_KEY", "o"),
        ("LC_ALL", "C"),
    ];
    let resolved = resolve_harness(&claude(), &machine(&[("claude", "2.1.330")], &env));
    assert_eq!(resolved.state, HarnessState::Ready);
    let want: BTreeMap<String, String> = [
        ("PATH", "/bin"),
        ("HOME", "/home/me"),
        ("LC_ALL", "C"),
        ("ANTHROPIC_API_KEY", "a"),
        ("ADAPTER_LOG", "1"),
        ("CLAUDE_CODE_EXECUTABLE", "/bin/claude"),
    ]
    .iter()
    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
    .collect();
    assert_eq!(resolved.env, want);
    assert_eq!(
        serde_json::to_value(&resolved.info).unwrap(),
        json!({ "id": "claude-code", "name": "Claude Code" })
    );
}

#[test]
fn finds_the_folder_its_sessions_are_kept_in_the_variable_it_names_else_its_home() {
    let mut kept = claude();
    kept.sessions_at = Some(
        serde_json::from_value(
            json!({ "env": "CLAUDE_CONFIG_DIR", "home": "~/.claude", "under": "projects" }),
        )
        .unwrap(),
    );
    let found = |env: &[(&str, &str)]| {
        resolve_harness(&kept, &machine(&[("claude", "2.1.330")], env)).sessions_dir
    };
    assert_eq!(found(&[]).as_deref(), Some("/home/me/.claude/projects"));
    assert_eq!(
        found(&[("CLAUDE_CONFIG_DIR", "/work/claude")]).as_deref(),
        Some("/work/claude/projects")
    );
    assert_eq!(
        found(&[("CLAUDE_CONFIG_DIR", "relative")]).as_deref(),
        Some("/home/me/.claude/projects")
    );
    let plain = resolve_harness(&claude(), &machine(&[("claude", "2.1.330")], &[]));
    assert_eq!(plain.sessions_dir, None);
}

#[test]
fn carries_the_modes_under_which_its_agent_acts_without_asking_only_when_named() {
    let mut open = claude();
    open.unguarded_modes = Some(serde_json::from_value(json!(["bypassPermissions"])).unwrap());
    let on = machine(&[("claude", "2.1.330")], &[]);
    let modes = resolve_harness(&open, &on).unguarded_modes.unwrap();
    assert_eq!(
        modes.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["bypassPermissions"]
    );
    let none = serde_json::to_value(resolve_harness(&claude(), &on)).unwrap();
    assert!(none.get("unguardedModes").is_none());
}

#[test]
fn says_a_command_is_missing_or_older_than_the_one_it_was_tested_with() {
    assert_eq!(
        state(&claude(), &machine(&[], &[])),
        json!({ "kind": "missing", "command": "claude" })
    );
    assert_eq!(
        state(&claude(), &machine(&[("claude", "2.1.327")], &[])),
        json!({ "kind": "outdated", "command": "claude", "found": "2.1.327", "tested": "2.1.330" })
    );
    assert_eq!(
        state(&claude(), &machine(&[("claude", "2.2.0")], &[])),
        json!({ "kind": "ready" })
    );
}

#[test]
fn names_the_command_that_decided_the_state_with_the_version_found_and_its_hints() {
    let hinted = def(json!({
        "id": "claude-code",
        "name": "Claude Code",
        "argv": ["node", "adapter.js"],
        "bind": { "CLAUDE_CODE_EXECUTABLE": "claude" },
        "requires": [{ "command": "claude", "tested": "2.1.330", "install": "get claude", "upgrade": "claude update" }],
    }));
    let checked = |machine: &Machine| {
        serde_json::to_value(resolve_harness(&hinted, machine).checked).unwrap()
    };
    let hints = json!({ "command": "claude", "tested": "2.1.330", "install": "get claude", "upgrade": "claude update" });
    assert_eq!(checked(&machine(&[], &[])), hints);
    let mut older_one = hints.clone();
    older_one["found"] = json!("2.1.327");
    assert_eq!(checked(&machine(&[("claude", "2.1.327")], &[])), older_one);
    let mut newer = hints;
    newer["found"] = json!("2.2.0");
    assert_eq!(checked(&machine(&[("claude", "2.2.0")], &[])), newer);
    let mut bare = claude();
    bare.bind = Some(BTreeMap::new());
    bare.requires = Some(Vec::new());
    assert_eq!(resolve_harness(&bare, &machine(&[], &[])).checked, None);
}

#[test]
fn compares_versions_part_by_part() {
    assert!(older(&version("2.1.9"), &version("2.1.10")));
    assert!(!older(&version("0.171.0"), &version("0.171.0")));
    assert!(!older(&version("1.0.0"), &version("0.999.999")));
    assert!(older(
        &version("1.0.99999999999999999999"),
        &version("1.0.100000000000000000000")
    ));
}
