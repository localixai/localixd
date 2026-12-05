//! A definition checked against the machine: which commands it needs are found and at what version,
//! the exact argv and environment to start it with, and where it keeps its sessions. The machine is
//! facts found beforehand (`probe`, run by the adapters), so resolving reads no disk and starts no
//! process (P1).
//!
//! The resolved harness is what the core runs sessions in; like the definition, it moves into
//! `localixd-contracts` with the wave that gives the core harnesses.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use localixd_harness::definition::{HarnessDefinition, Version};

use crate::environment::harness_environment;
use crate::error::MergeError;
use crate::merge::{Sources, merge_sourced};
use crate::path;

mod resolved;

pub use resolved::{CheckedCommand, HarnessInfo, HarnessState, ResolvedHarness};

/// The machine as resolving reads it: the daemon's environment, where each command asked for
/// was found (absent: not found), and what each version call printed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Machine {
    /// The daemon's environment.
    pub env: BTreeMap<String, String>,
    /// Each command found, by the name a definition gives it, at its absolute path.
    pub found: BTreeMap<String, String>,
    /// The version each `(path, args)` printed, when it printed one.
    pub versions: BTreeMap<(String, Vec<String>), Version>,
}

/// Two numbers written in decimal digits compared as numbers, however long.
fn digits_order(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// Whether `found` is older than `tested`, by major, minor and patch.
#[must_use]
pub fn older(found: &Version, tested: &Version) -> bool {
    let parts = found.as_str().split('.').zip(tested.as_str().split('.'));
    for (a, b) in parts {
        match digits_order(a, b) {
            Ordering::Less => return true,
            Ordering::Greater => return false,
            Ordering::Equal => {}
        }
    }
    false
}

/// The folder a harness keeps its sessions in, as its definition names it, made absolute.
fn sessions_dir(definition: &HarnessDefinition, env: &BTreeMap<String, String>) -> Option<String> {
    let at = definition.sessions_at.as_ref()?;
    let home = env.get("HOME").filter(|home| !home.is_empty());
    let named = at
        .env
        .as_ref()
        .and_then(|variable| env.get(variable.as_str()));
    // A relative folder in the variable is not where the harness looks either: its home is.
    let base = match (named, at.home.as_str().strip_prefix('~'), home) {
        (Some(named), _, _) if path::is_absolute(named) => named.clone(),
        (_, Some(rest), Some(home)) => path::join(&[home, rest]),
        _ => at.home.as_str().to_owned(),
    };
    if !path::is_absolute(&base) {
        return None;
    }
    Some(match &at.under {
        None => base,
        Some(under) => path::join(&[&base, under.as_str()]),
    })
}

/// A definition checked against the machine: found commands, versions, the exact environment.
#[must_use]
pub fn resolve_harness(definition: &HarnessDefinition, machine: &Machine) -> ResolvedHarness {
    let pass_env = definition.pass_env.as_deref().unwrap_or_default();
    let mut env = harness_environment(&machine.env, pass_env);
    let mut set_env = BTreeMap::new();
    for (name, value) in definition.env.iter().flatten() {
        set_env.insert(name.to_string(), value.clone());
    }
    let mut state = HarnessState::Ready;
    for (variable, command) in definition.bind.iter().flatten() {
        match machine.found.get(command.as_str()) {
            None => {
                state = HarnessState::Missing {
                    command: command.to_string(),
                };
            }
            Some(path) => {
                set_env.insert(variable.to_string(), path.clone());
            }
        }
    }
    env.extend(set_env.clone());
    let mut found: BTreeMap<&str, &Version> = BTreeMap::new();
    for need in definition.requires.iter().flatten() {
        if matches!(state, HarnessState::Missing { .. }) {
            break;
        }
        let Some(path) = machine.found.get(need.command.as_str()) else {
            state = HarnessState::Missing {
                command: need.command.to_string(),
            };
            break;
        };
        let Some(tested) = &need.tested else {
            continue;
        };
        let args = need
            .version_args
            .clone()
            .unwrap_or_else(|| vec!["--version".to_owned()]);
        let Some(version) = machine.versions.get(&(path.clone(), args)) else {
            continue;
        };
        found.insert(need.command.as_str(), version);
        if older(version, tested) {
            state = HarnessState::Outdated {
                command: need.command.to_string(),
                found: version.clone(),
                tested: tested.clone(),
            };
        }
    }
    ResolvedHarness {
        info: HarnessInfo {
            id: definition.id.clone(),
            name: definition.name.clone(),
            description: definition.description.clone(),
            icon: definition.icon.clone(),
        },
        checked: checked_command(definition, &state, &found),
        state,
        argv: definition.argv.clone(),
        env,
        set_env,
        source: None,
        removable: false,
        subagents: definition.subagents.clone(),
        limits: definition.limits.clone(),
        unguarded_modes: definition
            .unguarded_modes
            .as_ref()
            .map(|modes| modes.items().to_vec()),
        sessions_dir: sessions_dir(definition, &machine.env),
    }
}

/// The command that decided the state (the one missing or too old, else the first needed), with
/// the version found and the definition's hints for it.
fn checked_command(
    definition: &HarnessDefinition,
    state: &HarnessState,
    found: &BTreeMap<&str, &Version>,
) -> Option<CheckedCommand> {
    let requires = definition.requires.as_deref().unwrap_or_default();
    let command = match state {
        HarnessState::Missing { command } | HarnessState::Outdated { command, .. } => {
            command.clone()
        }
        HarnessState::Ready | HarnessState::Unsupported { .. } => {
            requires.first()?.command.to_string()
        }
    };
    let need = requires
        .iter()
        .find(|need| need.command.as_str() == command);
    Some(CheckedCommand {
        found: found
            .get(command.as_str())
            .map(|version| (*version).clone()),
        tested: need.and_then(|need| need.tested.clone()),
        install: need.and_then(|need| need.install.clone()),
        upgrade: need.and_then(|need| need.upgrade.clone()),
        url: need.and_then(|need| need.url.clone()),
        command,
    })
}

/// Every harness of the four sources merged, each checked against the machine with its source.
///
/// # Errors
/// As [`merge_sourced`].
pub fn resolve_harnesses(
    sources: Sources<'_>,
    machine: &Machine,
) -> Result<Vec<ResolvedHarness>, MergeError> {
    Ok(merge_sourced(sources)?
        .into_iter()
        .map(|sourced| ResolvedHarness {
            source: Some(sourced.source),
            removable: sourced.removable,
            ..resolve_harness(&sourced.definition, machine)
        })
        .collect())
}
