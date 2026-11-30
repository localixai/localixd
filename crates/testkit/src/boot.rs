//! The core's start in a simulated run: one harness, the fake, and a fixed wall clock.

use std::collections::BTreeMap;

use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::ids::HarnessId;
use localixd_core::{Boot, HarnessEntry, Launch};

/// The wall clock at a run's moment zero: 2025-11-28, fixed so a seed replays the same moments.
pub const WALL_MS: u64 = 1_764_288_000_000;

/// The core's start in a run: one harness, the fake, that can run, its sessions in
/// `/sessions/fake`.
#[must_use]
pub fn boot(seed: u64) -> Boot {
    let id = HarnessId::try_from("fake".to_owned()).unwrap_or_else(|_never| unreachable_id());
    let summary = HarnessSummary {
        id: id.clone(),
        name: "Fake".to_owned(),
        description: None,
        icon: None,
        state: HarnessStateKind::Ready,
        source: Some(HarnessSource::Config),
    };
    let launch = Launch {
        argv: vec!["fake-agent".to_owned()],
        env: BTreeMap::new(),
    };
    Boot {
        version: "0.1.0".to_owned(),
        harnesses: vec![HarnessEntry {
            summary,
            launch: Some(launch),
            sessions_dir: Some("/sessions/fake".to_owned()),
            checked: localixd_core::Checked::default(),
        }],
        default_harness: Some(id),
        harness_idle_ms: localixd_core::harnesses::IDLE_MS,
        seed,
        wall_ms: WALL_MS,
        access: localixd_core::access::Settings::default(),
        facts: BTreeMap::new(),
        learn_in: None,
        limits: BTreeMap::new(),
        rules: BTreeMap::new(),
    }
}

#[expect(
    clippy::panic,
    reason = "`fake` is a harness id; a run cannot start without one"
)]
pub(crate) fn unreachable_id() -> HarnessId {
    panic!("`fake` is not a harness id")
}
