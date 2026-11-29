//! A link whose service end went away without telling (site/content/docs/link.md, "Liveness"): silence with
//! no FIN is found within the 60 s the daemon allows, a FIN with no close frame at once, and
//! either way the daemon dials again and `link.status.json` says why it went down.

use crate::rig::{LINK_WITHIN, Rig};
use localixd_conformance::serve::{eventually, link_status};
use localixd_conformance::{Failure, Outcome, ensure};
use std::time::{Duration, Instant};

/// The status file once it reads `up`.
fn up(rig: &Rig) -> Outcome {
    let up = eventually(LINK_WITHIN, || {
        link_status(&rig.home).is_some_and(|status| status["state"] == "up")
    });
    ensure(up, || format!("never up: {:?}", link_status(&rig.home)))
}

/// After a drop and a new dial: the status says the link went down, and why.
fn went_down(rig: &Rig, why: &str) -> Outcome {
    let status = link_status(&rig.home).ok_or_else(|| Failure("no link.status.json".into()))?;
    let state = status["state"].as_str().unwrap_or_default();
    let reason = status["lastError"]["reason"].as_str().unwrap_or_default();
    ensure(
        ["up", "down"].contains(&state) && reason.contains(why),
        || format!("status after the drop: {status}"),
    )
}

/// The relay goes silent (no pings, nothing read, the TCP connection kept): the daemon drops
/// the link after 60 s with nothing heard, and dials again.
pub(crate) fn link_silent_relay_redials(rig: &mut Rig) -> Outcome {
    rig.linked()?;
    up(rig)?;
    rig.relay.go_silent();
    let silent = Instant::now();
    rig.relay.wait_link(2, Duration::from_secs(90))?;
    let after = silent.elapsed();
    ensure(after >= Duration::from_secs(50), || {
        format!("dialled again after {after:?}, before the silence allowed")
    })?;
    went_down(rig, "nothing heard")
}

/// The relay half-closes the link (a FIN, no close frame): down at once, seen as 1006, and
/// dialled again.
pub(crate) fn link_half_closed_redials(rig: &mut Rig) -> Outcome {
    rig.linked()?;
    up(rig)?;
    rig.relay.half_close();
    let cut = Instant::now();
    rig.relay.wait_link(2, Duration::from_secs(15))?;
    let after = cut.elapsed();
    ensure(after < Duration::from_secs(15), || {
        format!("dialled after {after:?}")
    })?;
    went_down(rig, "1006")
}
