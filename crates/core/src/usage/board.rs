//! The board itself: what each harness last said of each window, taken from its `_meta` as it
//! comes or from its program's answer, kept in its facts, and the calls that read the board
//! (`list`, `refresh`), answered at once.

use localixd_contracts::ext::usage::{UsageListResult, UsageWindow};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::store::{HarnessFacts, KeptUsage};
use localixd_contracts::time::Now;
use localixd_contracts::wire::Meta;

use super::view::may_see;
use super::{Usage, Waiting};
use crate::machine::{self, Caller};
use crate::{StoreCall, World};

/// One harness's figure and its reset.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Entry {
    /// Each window it said, in the order it first said them.
    pub(super) windows: Vec<UsageWindow>,
    /// When it last said them, in milliseconds since the Unix epoch (an earlier run's, as kept).
    pub(super) said: Option<u64>,
    /// The reset armed for its windows, and when.
    pub(super) reset: Option<Now>,
    /// When its program was last asked, this run.
    pub(super) asked: Option<Now>,
    /// Whether its program is being asked now.
    pub(super) asking: bool,
}

impl Usage {
    /// What a harness sent carried this `_meta`, as it came (before the cut, D4): the windows it
    /// speaks of by the harness's `limits`, if any, are the figure from now on, kept, and the
    /// watchers are told when a use or a reset moved. A harness without `limits`, or whose word
    /// is its program's answer, says nothing here.
    pub fn said(&mut self, world: &mut World, harness: &HarnessId, meta: &Meta) {
        let Some(windows) = self
            .limits
            .get(harness)
            .filter(|limits| limits.ask.is_none())
            .map(|limits| limits.read(meta, world.wall_millis()))
            .filter(|windows| !windows.is_empty())
        else {
            return;
        };
        if self.take(world, harness, windows) {
            self.moved(world, harness);
        }
    }

    /// `windows` as the harness's figure from now on, said now: whether a use or a reset moved.
    pub(super) fn take(
        &mut self,
        world: &World,
        harness: &HarnessId,
        windows: Vec<UsageWindow>,
    ) -> bool {
        let entry = self.entry_mut(harness);
        entry.said = Some(world.wall_millis());
        let mut moved = false;
        for window in windows {
            match entry.windows.iter_mut().find(|was| was.id == window.id) {
                Some(was)
                    if was.used_percent == window.used_percent
                        && was.resets_at == window.resets_at => {}
                Some(was) => {
                    *was = window;
                    moved = true;
                }
                None => {
                    entry.windows.push(window);
                    moved = true;
                }
            }
        }
        moved
    }

    /// The harness's figure moved: kept, its reset armed while someone watches, and told.
    pub(super) fn moved(&mut self, world: &mut World, harness: &HarnessId) {
        self.keep(world, harness);
        if !self.watchers.is_empty() {
            self.set_reset(world, harness);
        }
        self.tell(world, harness);
    }

    /// The harness's windows kept in its facts, for the next start.
    fn keep(&self, world: &mut World, harness: &HarnessId) {
        let Some((windows, said_at_ms)) = self
            .entry(harness)
            .and_then(|entry| Some((entry.windows.clone(), entry.said?)))
        else {
            return;
        };
        let change = HarnessFacts {
            usage: Some(KeptUsage {
                windows,
                said_at_ms,
            }),
            ..HarnessFacts::default()
        };
        let call = StoreCall::SaveFacts {
            harness: harness.clone(),
            change: Box::new(change),
        };
        world.store(
            call,
            machine::Waiting::Usage(Waiting::Kept(harness.clone())),
        );
    }

    /// `list` and `refresh`: every harness the device may see, as the board holds it now.
    pub(super) fn list(&self, world: &mut World, from: Caller) {
        let usage = Self::shown(world, from)
            .iter()
            .filter_map(|harness| self.view(world, harness))
            .collect();
        world.answer_with(from.conn, from.req, &UsageListResult { usage, meta: None });
    }

    /// The harnesses the caller's device may see, in the pool's order.
    pub(super) fn shown(world: &World, from: Caller) -> Vec<HarnessId> {
        let Some(peer) = world.peers().get(from.conn) else {
            return Vec::new();
        };
        world
            .pool()
            .entries()
            .iter()
            .map(|entry| entry.summary.id.clone())
            .filter(|harness| may_see(peer.grant(), harness))
            .collect()
    }

    /// Whether the harness tells its usage (its definition has `limits`).
    pub(super) fn covers(&self, harness: &HarnessId) -> bool {
        self.limits.contains_key(harness)
    }

    pub(super) fn entry(&self, harness: &HarnessId) -> Option<&Entry> {
        self.entries.get(harness)
    }

    pub(super) fn entry_mut(&mut self, harness: &HarnessId) -> &mut Entry {
        self.entries.entry(harness.clone()).or_default()
    }
}
