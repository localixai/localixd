//! A held figure as it is sent: its age by the daemon's clock and whether a window has reset since
//! it was said; and who hears it, by `usage.read` for that harness.

use localixd_contracts::access::{AskTarget, Capability, Decision, DeviceGrant};
use localixd_contracts::ext::usage::{
    HarnessUsage, UsageChanged, UsageReason, UsageState, UsageWindow,
};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::time::Timestamp;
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
pub(super) fn past_reset(windows: &[UsageWindow], wall_ms: u64) -> bool {
    windows.iter().any(|window| {
        window
            .resets_at
            .as_ref()
            .and_then(Timestamp::unix_millis)
            .is_some_and(|at| at <= wall_ms)
    })
}

impl Usage {
    /// The harness's figure as sent now: `ok` with what it last said (no window before it says
    /// one), or `unavailable`, `not-supported` without `limits`; none past the year 9999, which
    /// the wire cannot write.
    pub(super) fn view(&self, world: &World, harness: &HarnessId) -> Option<HarnessUsage> {
        let wall = world.wall_millis();
        let entry = self.entry(harness);
        let checked = entry.and_then(|entry| entry.said).unwrap_or(wall);
        let windows = entry.map_or_else(Vec::new, |entry| entry.windows.clone());
        let (state, reason) = if self.covers(harness) {
            (UsageState::Ok, None)
        } else {
            (UsageState::Unavailable, Some(UsageReason::NotSupported))
        };
        // A figure kept by an earlier run is as old as it is; one from a clock set back, none.
        let age = wall.saturating_sub(checked);
        Some(HarnessUsage {
            harness: harness.clone(),
            state,
            reason,
            stale: past_reset(&windows, wall),
            windows,
            checked_at: Timestamp::from_unix_millis(checked)?,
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
