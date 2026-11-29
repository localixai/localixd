//! A held figure as it is sent: its age by the daemon's clock and whether a window has reset since
//! it was said; and who hears it, by `usage.read` for that harness.

use localixd_contracts::access::{AskTarget, Capability, Decision, DeviceGrant};
use localixd_contracts::ext::usage::{
    HarnessUsage, UsageChanged, UsageReason, UsageState, UsageWindow,
};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::time::{Now, Timestamp};
use localixd_contracts::wire::Count;

use super::Usage;
use crate::World;

/// Whether a device may see a harness's usage now: `usage.read` allowed, inside its harnesses.
pub(super) fn may_see(grant: &DeviceGrant, harness: &HarnessId) -> bool {
    let target = AskTarget {
        folder: None,
        harness: Some(harness.clone()),
    };
    // `usage.read` names no folder, so the gate leaves its harnesses to this check.
    grant.decide(Capability::UsageRead, &target) == Decision::Allow && grant.reaches(&target)
}

/// Whether a window has reset by `wall_ms`: its figure says nothing any more.
fn past_reset(windows: &[UsageWindow], wall_ms: u64) -> bool {
    windows.iter().any(|window| {
        window
            .resets_at
            .as_ref()
            .and_then(Timestamp::unix_millis)
            .is_some_and(|at| at <= wall_ms)
    })
}

/// The wall clock's milliseconds at the core's moment `at`.
fn wall_ms_at(world: &World, at: Now) -> u64 {
    let zero = world.wall_millis().saturating_sub(world.now().as_millis());
    zero.saturating_add(at.as_millis())
}

impl Usage {
    /// The harness's figure as sent now: `ok` with what it last said (no window before it says
    /// one), or `unavailable`, `not-supported` without `limits`; none past the year 9999, which
    /// the wire cannot write.
    pub(super) fn view(&self, world: &World, harness: &HarnessId) -> Option<HarnessUsage> {
        let now = world.now();
        let entry = self.entry(harness);
        let checked = entry.and_then(|entry| entry.said).unwrap_or(now);
        let windows = entry.map_or_else(Vec::new, |entry| entry.windows.clone());
        let (state, reason) = if self.covers(harness) {
            (UsageState::Ok, None)
        } else {
            (UsageState::Unavailable, Some(UsageReason::NotSupported))
        };
        let age = now.as_millis().saturating_sub(checked.as_millis());
        Some(HarnessUsage {
            harness: harness.clone(),
            state,
            reason,
            stale: past_reset(&windows, world.wall_millis()),
            windows,
            checked_at: Timestamp::from_unix_millis(wall_ms_at(world, checked))?,
            age_ms: Count::new(age).ok()?,
        })
    }

    /// The harness's figure to every watcher whose device may still see it.
    pub(super) fn tell(&self, world: &mut World, harness: &HarnessId) {
        let Some(usage) = self.view(world, harness) else {
            return;
        };
        let hearing: Vec<_> = self
            .watchers
            .iter()
            .copied()
            .filter(|conn| {
                world
                    .peers()
                    .get(*conn)
                    .is_some_and(|peer| may_see(peer.grant(), harness))
            })
            .collect();
        if hearing.is_empty() {
            return;
        }
        let Ok(params) = world.serialized(&UsageChanged { usage: vec![usage] }) else {
            return;
        };
        for conn in hearing {
            world.notify(conn, "_ai.localix/usage/changed", params.clone());
        }
    }
}
