//! What a harness does outside the daemon: heard from the folder it keeps its sessions in, by the
//! names of the files changed. A changed name of a session the daemon is busy in is its own; any
//! other has the sessions it names read again, and each moved one is shown `running` until the
//! folder has been quiet for [`OUTSIDE_QUIET_MS`]: one due moment per harness, armed by the latest
//! write and moved only by the next, which reads nothing when it comes.

use std::collections::BTreeSet;
use std::time::Duration;

use localixd_contracts::ext::sessions::SessionOp;
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::time::Timestamp;

use super::changes::Where;
use super::reads::Want;
use super::{Due, Index};
use crate::io::WatchCall;
use crate::{World, machine};

/// How long after the last outside write said by the watch an outside turn is taken as over: the
/// watch says a write within a second (the session files' `MOST_MS`), with room to spare.
pub const OUTSIDE_QUIET_MS: u64 = 3_000;

/// A session written outside, within an outside turn not yet quiet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Outside {
    pub(crate) harness: HarnessId,
    /// When the turn began, as the wire writes it.
    pub(crate) since: Option<Timestamp>,
}

impl Index {
    /// Follows the folder the harness keeps its sessions in from now on, before any of its list
    /// is read, so nothing written meanwhile goes unheard; asked once per harness.
    pub(crate) fn follow(&mut self, world: &mut World, harness: &HarnessId) {
        if self.followed.contains(harness) {
            return;
        }
        let Some(root) = world
            .pool()
            .entry(harness)
            .and_then(|entry| entry.sessions_dir.clone())
        else {
            return;
        };
        self.followed.insert(harness.clone());
        world.watch(WatchCall::Follow {
            harness: harness.clone(),
            root,
        });
    }

    /// Names of files changed in a harness's sessions folder (`None`: not known which). The rest
    /// of a session the daemon is busy in are read now when a client listens and the harness was
    /// read before, else when one next lists.
    pub(crate) fn heard(
        &mut self,
        world: &mut World,
        harness: &HarnessId,
        names: Option<Vec<String>>,
    ) {
        let listening = world.peers().iter().any(|(_, peer)| peer.initialized());
        let now = listening && self.built(harness);
        let Some(names) = names else {
            return self.want(world, harness, Want::All, now);
        };
        let busy: Vec<String> = self
            .rows
            .in_harness(harness)
            .into_iter()
            .filter(|id| self.own_now(world.now(), id))
            .filter_map(|id| {
                self.rows
                    .get(&id)
                    .and_then(|row| row.harness_session.clone())
            })
            .collect();
        let outside: BTreeSet<String> = names
            .into_iter()
            .filter(|name| !busy.iter().any(|id| name.contains(id.as_str())))
            .collect();
        if outside.is_empty() {
            return;
        }
        self.arm_quiet(world, harness);
        self.want(world, harness, Want::Names(outside), now);
    }

    /// A row's change from a read: one an outside write named runs until its folder is quiet.
    pub(crate) fn told(&mut self, world: &mut World, id: &SessionId, op: SessionOp, named: bool) {
        if named && let Some(row) = self.rows.get(id) {
            let harness = row.harness.clone();
            if !self.outside.contains_key(id) {
                let since = world.wall();
                self.outside.insert(
                    id.clone(),
                    Outside {
                        harness: harness.clone(),
                        since,
                    },
                );
            }
            if !self.quiet.contains(&harness) {
                self.arm_quiet(world, &harness);
            }
        }
        self.tell_row(world, id, op);
    }

    /// The harness's outside turn is over [`OUTSIDE_QUIET_MS`] after its latest write.
    fn arm_quiet(&mut self, world: &mut World, harness: &HarnessId) {
        let Some(slot) = slot_of(world, harness) else {
            return;
        };
        self.quiet.insert(harness.clone());
        let at = world.now().after(Duration::from_millis(OUTSIDE_QUIET_MS));
        world.arm(at, machine::Due::Index(Due::Quiet(slot)));
    }

    /// The harness's folder was quiet long enough: each of its outside sessions is idle again,
    /// told without asking the harness.
    pub(crate) fn quiet(&mut self, world: &mut World, slot: u32) {
        let Some(harness) = harness_at(world, slot) else {
            return;
        };
        self.quiet.remove(&harness);
        let over: Vec<SessionId> = self
            .outside
            .iter()
            .filter(|(_, outside)| outside.harness == harness)
            .map(|(id, _)| id.clone())
            .collect();
        for id in over {
            self.outside.remove(&id);
            self.tell_row(world, &id, SessionOp::Updated);
        }
    }

    /// The harness no longer lists the session.
    pub(crate) fn drop_row(&mut self, world: &mut World, id: &SessionId) {
        let Some(row) = self.rows.remove(id) else {
            return;
        };
        self.outside.remove(id);
        let at = Where {
            folder: row.cwd,
            harness: row.harness,
        };
        self.tell(world, at, SessionOp::Deleted, id.clone(), None);
    }
}

/// A harness's place among the pool's entries, fixed at boot: the key of its quiet moment.
fn slot_of(world: &World, harness: &HarnessId) -> Option<u32> {
    let at = world
        .pool()
        .entries()
        .iter()
        .position(|entry| &entry.summary.id == harness)?;
    u32::try_from(at).ok()
}

fn harness_at(world: &World, slot: u32) -> Option<HarnessId> {
    let at = usize::try_from(slot).ok()?;
    world
        .pool()
        .entries()
        .get(at)
        .map(|entry| entry.summary.id.clone())
}
