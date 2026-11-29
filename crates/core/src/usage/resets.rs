//! When a figure goes stale: one due moment per harness, its windows' nearest reset still to
//! come, armed only while a client watches. Never a period (E5).

use std::time::Duration;

use localixd_contracts::ids::HarnessId;
use localixd_contracts::time::Timestamp;

use super::{Due, Usage};
use crate::{ConnId, World, machine};

/// A harness's place among the pool's entries: the key of its due moment.
fn slot(world: &World, harness: &HarnessId) -> Option<u32> {
    let at = world
        .pool()
        .entries()
        .iter()
        .position(|entry| entry.summary.id == *harness)?;
    u32::try_from(at).ok()
}

/// The harness at a place among the pool's entries.
fn at_slot(world: &World, slot: u32) -> Option<HarnessId> {
    let at = usize::try_from(slot).ok()?;
    world
        .pool()
        .entries()
        .get(at)
        .map(|entry| entry.summary.id.clone())
}

impl Usage {
    /// A watcher from now on: each harness that said a window gets its nearest reset armed.
    pub(super) fn watch(&mut self, world: &mut World, conn: ConnId) {
        self.watchers.insert(conn);
        let said: Vec<HarnessId> = self
            .entries
            .iter()
            .filter(|(harness, entry)| self.covers(harness) && entry.reset.is_none())
            .map(|(harness, _)| harness.clone())
            .collect();
        for harness in &said {
            self.set_reset(world, harness);
        }
    }

    /// With no watcher left, no reset stays armed.
    pub(super) fn unwatch(&mut self, world: &mut World, conn: ConnId) {
        if !self.watchers.remove(&conn) || !self.watchers.is_empty() {
            return;
        }
        let harnesses: Vec<HarnessId> = self.entries.keys().cloned().collect();
        for harness in &harnesses {
            self.disarm_reset(world, harness);
        }
    }

    fn disarm_reset(&mut self, world: &mut World, harness: &HarnessId) {
        if self.entry_mut(harness).reset.take().is_some()
            && let Some(slot) = slot(world, harness)
        {
            world.disarm(&machine::Due::Usage(Due::Reset(slot)));
        }
    }

    /// Arms the harness's reset for its windows' nearest reset still to come, or none.
    pub(super) fn set_reset(&mut self, world: &mut World, harness: &HarnessId) {
        self.disarm_reset(world, harness);
        let Some(slot) = slot(world, harness) else {
            return;
        };
        let wall = world.wall_millis();
        let next = self.entry(harness).and_then(|entry| {
            entry
                .windows
                .iter()
                .filter_map(|window| window.resets_at.as_ref().and_then(Timestamp::unix_millis))
                .filter(|at| *at > wall)
                .min()
        });
        let Some(next) = next else {
            return;
        };
        let at = world.now().after(Duration::from_millis(next - wall));
        world.arm(at, machine::Due::Usage(Due::Reset(slot)));
        self.entry_mut(harness).reset = Some(at);
    }

    /// A window reset: its figure says nothing now. The watchers are told, and the next reset
    /// is armed.
    pub(super) fn due_reset(&mut self, world: &mut World, slot: u32) {
        let Some(harness) = at_slot(world, slot) else {
            return;
        };
        self.entry_mut(&harness).reset = None;
        if self.watchers.is_empty() {
            return;
        }
        self.tell(world, &harness);
        self.set_reset(world, &harness);
    }
}
