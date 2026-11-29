//! What each harness's slash commands are, learned from what it offers: an
//! `available_commands_update` of any of its sessions, the `availableCommands` of a
//! `session/new`, load or resume answer, a live `session/options` answer. So `session/options`
//! answers them before a session exists (`options_of.rs`), as it answers the options learned.
//!
//! Commands are kept per folder, since a project adds commands of its own, with the harness's
//! latest as the fallback for a folder not seen yet. At most [`FOLDERS`] folders per harness, the
//! least recently seen dropped first (S6). They are saved in the harness's facts, the whole of
//! them each time they change, so an earlier run's are known at boot (D5, `Boot::facts`).

use std::collections::{BTreeMap, VecDeque};

use localixd_contracts::acp::AvailableCommand;
use localixd_contracts::ids::HarnessId;
use localixd_contracts::store::{FolderCommands, HarnessCommands, HarnessFacts};
use serde_json::Value;

use super::{Sessions, Wait, Waiting};
use crate::World;
use crate::effect::StoreCall;
use crate::machine;

/// The most folders whose commands are kept per harness.
pub(crate) const FOLDERS: usize = 32;

/// Each harness's commands as it last offered them.
#[derive(Debug, Default)]
pub(crate) struct Commands(BTreeMap<HarnessId, Known>);

/// One harness's commands: the latest anywhere, and each folder's, the most recent last.
#[derive(Debug, Default)]
struct Known {
    latest: Value,
    folders: VecDeque<(String, Value)>,
}

impl Commands {
    /// The commands earlier runs learned (the store's facts at boot).
    pub(crate) fn remembering(facts: &BTreeMap<HarnessId, HarnessFacts>) -> Self {
        let known = facts.iter().filter_map(|(harness, facts)| {
            let kept = facts.commands.as_ref()?;
            let folders = kept.folders.iter().rev().take(FOLDERS).rev();
            let folders = folders
                .filter_map(|folder| Some((folder.cwd.clone(), json_of(&folder.commands)?)))
                .collect();
            let latest = json_of(&kept.latest)?;
            Some((harness.clone(), Known { latest, folders }))
        });
        Self(known.collect())
    }

    /// What a session of `harness` in `cwd` would offer: the folder's, else the harness's latest.
    pub(crate) fn of(&self, harness: &HarnessId, cwd: &str) -> Option<&Value> {
        let known = self.0.get(harness)?;
        let folder = known.folders.iter().rev().find(|(seen, _)| seen == cwd);
        Some(folder.map_or(&known.latest, |(_, commands)| commands))
    }

    /// Learns `commands` the harness offered in `cwd` (a list; anything else teaches nothing).
    /// Returns what to save when what is known changed.
    fn learn(
        &mut self,
        harness: &HarnessId,
        cwd: &str,
        commands: &Value,
    ) -> Option<HarnessCommands> {
        if !commands.is_array() {
            return None;
        }
        let known = self.0.entry(harness.clone()).or_default();
        let at = known.folders.iter().position(|(seen, _)| seen == cwd);
        let newest = at.is_some_and(|at| at + 1 == known.folders.len());
        let same = at
            .and_then(|at| known.folders.get(at))
            .is_some_and(|(_, kept)| kept == commands);
        if newest && same && known.latest == *commands {
            return None;
        }
        if let Some(at) = at {
            known.folders.remove(at);
        }
        known.folders.push_back((cwd.to_owned(), commands.clone()));
        while known.folders.len() > FOLDERS {
            known.folders.pop_front();
        }
        commands.clone_into(&mut known.latest);
        Some(known.saved())
    }
}

impl Known {
    /// As the store keeps it: each command that reads as ACP's, the rest left out, as ACP's own
    /// `available_commands_update` skips an item it cannot read.
    fn saved(&self) -> HarnessCommands {
        let folders = self.folders.iter().map(|(cwd, commands)| FolderCommands {
            cwd: cwd.clone(),
            commands: typed(commands),
        });
        HarnessCommands {
            latest: typed(&self.latest),
            folders: folders.collect(),
        }
    }
}

/// The commands of a list that read as ACP's.
fn typed(commands: &Value) -> Vec<AvailableCommand> {
    commands.as_array().map_or_default(|items| {
        items
            .iter()
            .filter_map(|item| serde_json::from_value(item.clone()).ok())
            .collect()
    })
}

/// Commands as the wire carries them.
fn json_of<T: serde::Serialize>(commands: &T) -> Option<Value> {
    serde_json::to_value(commands).ok()
}

impl Sessions {
    /// Learns the commands `harness` offered in `cwd`, and tells the store when they changed.
    pub(super) fn learn_commands(
        &mut self,
        world: &mut World,
        (harness, cwd): (&HarnessId, &str),
        commands: Option<&Value>,
    ) {
        let Some(change) =
            commands.and_then(|commands| self.commands.learn(harness, cwd, commands))
        else {
            return;
        };
        let change = HarnessFacts {
            commands: Some(change),
            ..HarnessFacts::default()
        };
        let call = StoreCall::SaveFacts {
            harness: harness.clone(),
            change: Box::new(change),
        };
        world.store(call, machine::Waiting::Sessions(Waiting(Wait::Written)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn command(name: &str) -> Value {
        json!([{ "type": "command", "name": name, "description": name }])
    }

    fn harness() -> HarnessId {
        HarnessId::try_from("h".to_owned()).unwrap()
    }

    #[test]
    fn a_folder_has_its_own_and_one_not_seen_the_latest() {
        let mut commands = Commands::default();
        let (here, there) = (command("a"), command("b"));
        assert!(commands.learn(&harness(), "/p", &here).is_some());
        assert!(commands.learn(&harness(), "/q", &there).is_some());
        assert_eq!(commands.of(&harness(), "/p"), Some(&here));
        assert_eq!(commands.of(&harness(), "/new"), Some(&there));
        assert!(
            commands.learn(&harness(), "/q", &there).is_none(),
            "nothing changed"
        );
        assert!(
            commands.learn(&harness(), "/q", &json!({})).is_none(),
            "not a list"
        );
    }

    #[test]
    fn at_most_so_many_folders_are_kept_the_least_recent_dropped() {
        let mut commands = Commands::default();
        for n in 0..=FOLDERS {
            commands.learn(&harness(), &format!("/{n}"), &command(&n.to_string()));
        }
        let saved = commands.learn(&harness(), "/1", &json!([])).unwrap();
        assert_eq!(saved.folders.len(), FOLDERS);
        assert!(saved.folders.iter().all(|folder| folder.cwd != "/0"));
        assert_eq!(saved.folders.last().unwrap().cwd, "/1");
        let facts = BTreeMap::from([(
            harness(),
            HarnessFacts {
                commands: Some(saved),
                ..HarnessFacts::default()
            },
        )]);
        let again = Commands::remembering(&facts);
        assert_eq!(again.of(&harness(), "/1"), Some(&json!([])));
        assert_eq!(again.of(&harness(), "/2"), Some(&command("2")));
    }
}
