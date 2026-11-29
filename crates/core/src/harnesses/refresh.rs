//! The harnesses checked against this machineagain (`_ai.localix/harnesses/refresh`): each entry
//! found takes its new state, one no longer found is `missing` (never forgotten: a client may hold
//! its id), and one found speaking another ACP version stays so while it is started the same way.
//! What changed is each harness's state and the version found.

use localixd_contracts::ext::harnesses::HarnessStateKind;
use localixd_contracts::ids::HarnessId;

use super::{HarnessEntry, Pool};

/// What tells a harness's check from another: its state and the version found.
fn key(entry: &HarnessEntry) -> (HarnessStateKind, Option<&str>) {
    (entry.summary.state, entry.checked.found.as_deref())
}

const fn runs(state: HarnessStateKind) -> bool {
    matches!(state, HarnessStateKind::Ready | HarnessStateKind::Outdated)
}

impl Pool {
    /// Takes the harnesses `found` by a check of the machine; answers the ids whose state or
    /// version changed, a harness gone among them, in the order the pool lists them.
    pub(crate) fn update(&mut self, found: Vec<HarnessEntry>) -> Vec<HarnessId> {
        let before: Vec<(HarnessId, (HarnessStateKind, Option<String>))> = self
            .entries
            .iter()
            .map(|entry| {
                let (state, version) = key(entry);
                (
                    entry.summary.id.clone(),
                    (state, version.map(str::to_owned)),
                )
            })
            .collect();
        for known in &mut self.entries {
            let gone = found
                .iter()
                .all(|entry| entry.summary.id != known.summary.id);
            if gone && known.summary.state != HarnessStateKind::Missing {
                let command = known
                    .checked
                    .command
                    .clone()
                    .or_else(|| known.launch.as_ref()?.argv.first().cloned());
                known.summary.state = HarnessStateKind::Missing;
                known.checked.command = command;
                known.launch = None;
            }
        }
        for entry in found {
            let entry = self.kept(entry);
            match self.entry_mut(&entry.summary.id) {
                Some(known) => *known = entry,
                None => self.entries.push(entry),
            }
        }
        self.entries
            .iter()
            .filter(|entry| {
                let was = before.iter().find(|(id, _)| *id == entry.summary.id);
                was.is_none_or(|(_, (state, version))| (*state, version.as_deref()) != key(entry))
            })
            .map(|entry| entry.summary.id.clone())
            .collect()
    }

    /// `entry` as checked, still `unsupported` when it was found so and is started the same way.
    fn kept(&mut self, mut entry: HarnessEntry) -> HarnessEntry {
        let id = &entry.summary.id;
        let Some(argv) = self.unsupported.get(id) else {
            return entry;
        };
        if !runs(entry.summary.state) {
            return entry;
        }
        let same = entry
            .launch
            .as_ref()
            .is_some_and(|launch| launch.argv == *argv);
        if same {
            entry.summary.state = HarnessStateKind::Unsupported;
        } else {
            self.unsupported.remove(id);
        }
        entry
    }
}
