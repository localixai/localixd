//! The link's conformance (AGENTS.md V3): each case runs `localixd serve` against a fake
//! service's relay (`localixd_conformance::relay`), with a browser that pairs and opens as
//! the web does, and asserts the outcome (close codes and reasons, the device `initialize` names,
//! the status file, the dials). Where the opened ACP is deterministic it is also compared with
//! its recorded trace (`link/traces/`, recorded from the Bun daemon: the contract;
//! `LOCALIXD_CONFORMANCE_RECORD=1` rewrites it, for an intended change of the contract only).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure (clippy.toml allows this in #[test] fns only)"
)]
#[path = "link/alive.rs"]
mod alive;
#[path = "link/browser.rs"]
mod browser;
#[path = "link/pairing.rs"]
mod pairing;
#[path = "link/rig.rs"]
mod rig;
#[path = "link/tamper.rs"]
mod tamper;

use localixd_conformance::{Failure, Outcome};
use rig::Rig;
use std::path::Path;

/// The cases whose opened ACP is compared with its recording: the rest assert
/// outcomes only (a random canary, session ids, refusals with no ACP at all).
const TRACED: &[&str] = &["link_pair_then_open", "link_reopen_with_ik"];

/// What of a traced case is an id: the browser's device, named from its random key.
const IDS: &[&str] = &["/result/_meta/ai.localix~1daemon/access/device"];

fn here() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/link"))
}

fn run(case: &str, body: fn(&mut Rig) -> Outcome) -> Outcome {
    let mut rig = Rig::new(Path::new(env!("CARGO_BIN_EXE_localixd")))?;
    body(&mut rig).map_err(|Failure(why)| rig.failed(&why))?;
    if !TRACED.contains(&case) {
        return Ok(());
    }
    let lines = rig.trace.lines(&[], IDS);
    localixd_conformance::golden::check(here(), case, &lines)
}

fn check(case: &str, body: fn(&mut Rig) -> Outcome) {
    if let Err(Failure(why)) = run(case, body) {
        panic!("{case}: {why}");
    }
}

/// One test for each case.
macro_rules! cases {
    ($($module:ident :: $case:ident),* $(,)?) => {$(
        #[test]
        fn $case() {
            check(stringify!($case), $module::$case);
        }
    )*};
}

cases!(
    pairing::link_pair_then_open,
    pairing::link_reopen_with_ik,
    pairing::link_wrong_psk,
    pairing::link_revoked_device,
    pairing::link_access_log,
    tamper::link_swapped_static_key,
    tamper::link_bit_flip,
    tamper::link_replayed_first,
    tamper::link_stolen_credential,
    tamper::link_canary_sealed,
    alive::link_silent_relay_redials,
    alive::link_half_closed_redials,
);
