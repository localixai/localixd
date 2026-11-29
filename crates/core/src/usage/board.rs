//! The board itself: what each harness last said of each window, taken from its `_meta` as it
//! comes, and the calls that read the board (`list`, `refresh`), answered at once.

use localixd_contracts::ext::usage::{UsageListResult, UsageWindow};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::time::Now;
use localixd_contracts::wire::Meta;

use super::Usage;
use super::view::may_see;
use crate::World;
use crate::machine::Caller;

/// One harness's figure and its reset.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Entry {
    /// Each window it said, in the order it first said them.
    pub(super) windows: Vec<UsageWindow>,
    /// When it last said one.
    pub(super) said: Option<Now>,
    /// The reset armed for its windows, and when.
    pub(super) reset: Option<Now>,
}

impl Usage {
    /// What a harness sent carried this `_meta`, as it came (before the cut, D4): the window it
    /// speaks of by the harness's `limits`, if any, is the figure from now on, and the watchers
    /// are told when its use or its reset moved. A harness without `limits` says nothing here.
    pub fn said(&mut self, world: &mut World, harness: &HarnessId, meta: &Meta) {
        let Some(window) = self
            .limits
            .get(harness)
            .and_then(|limits| limits.read(meta, world.wall_millis()))
        else {
            return;
        };
        let now = world.now();
        let entry = self.entries.entry(harness.clone()).or_default();
        entry.said = Some(now);
        let windows = &mut entry.windows;
        let moved = match windows.iter_mut().find(|was| was.id == window.id) {
            Some(was)
                if was.used_percent == window.used_percent && was.resets_at == window.resets_at =>
            {
                false
            }
            Some(was) => {
                *was = window;
                true
            }
            None => {
                windows.push(window);
                true
            }
        };
        if !moved {
            return;
        }
        if !self.watchers.is_empty() {
            self.set_reset(world, harness);
        }
        self.tell(world, harness);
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
    fn shown(world: &World, from: Caller) -> Vec<HarnessId> {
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
