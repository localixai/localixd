//! A harness process's life as clients see it: `session/options` for a new chat starts the harness
//! once, without waiting for it, so the `session/new` that follows finds it running; a harness
//! that cannot start leaves the options answered; a device that may not start a session there
//! starts nothing. A process nothing holds is stopped at its idle moment, never while a turn
//! runs, and a session of it opens again in a new process (D6). The core in process, the harness
//! answered by the test.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a broken expectation is the test's failure"
)]

#[path = "sessions/rig.rs"]
#[allow(
    dead_code,
    reason = "shared by several test targets, each using part of it"
)]
mod rig;
#[path = "sessions/seen.rs"]
#[allow(
    dead_code,
    reason = "shared by several test targets, each using part of it"
)]
mod seen;

use std::collections::BTreeMap;

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_core::harnesses::IDLE_MS;
use localixd_core::{ConnId, Ended, HarnessEntry, HarnessEvent, Input};
use rig::{CWD, Rig};
use serde_json::{Value, json};

/// `session/options` for a new session in the rig's folder, in `harness` when named.
fn options(rig: &mut Rig, me: ConnId, harness: Option<&str>) -> Result<Value, i32> {
    let mut ask = json!({ "cwd": CWD });
    if let Some(harness) = harness {
        ask["_meta"] = json!({ "ai.localix/harness": { "id": harness } });
    }
    let req = rig.request(me, "session/options", ask);
    Rig::answer_to(&rig.drain(me), req)
}

/// The clock moves to `at` and what is due there comes due.
fn at(rig: &mut Rig, at: u64) {
    rig.now = at;
    rig.feed(Input::Due);
}

#[test]
fn options_for_a_new_chat_start_the_harness_once_and_the_new_session_finds_it_running() {
    let mut rig = Rig::new();
    let me = rig.client();
    assert!(options(&mut rig, me, None).is_ok());
    assert_eq!(rig.spawned.len(), 1, "started by the options");
    assert!(options(&mut rig, me, None).is_ok());
    assert_eq!(rig.spawned.len(), 1, "not started again while it runs");
    assert!(
        !rig.was_asked("session/options"),
        "answered from what is learned"
    );
    let warmed = rig.harness.unwrap();
    rig.request(me, "session/new", json!({ "cwd": CWD, "mcpServers": [] }));
    assert_eq!(rig.take("session/new").conn, warmed);
    assert_eq!(rig.spawned.len(), 1);
}

#[test]
fn a_harness_that_cannot_start_leaves_the_options_answered() {
    let missing = HarnessEntry {
        summary: HarnessSummary {
            id: "gone".to_owned().try_into().unwrap(),
            name: "Gone".to_owned(),
            description: None,
            icon: None,
            state: HarnessStateKind::Missing,
            source: Some(HarnessSource::Config),
        },
        launch: None,
        sessions_dir: None,
        checked: localixd_core::Checked::default(),
    };
    let fake = Rig::new().harnesses.remove(0);
    let mut rig = Rig::booted(vec![fake, missing], BTreeMap::new());
    let me = rig.client();
    assert!(options(&mut rig, me, Some("gone")).is_ok());
    assert!(rig.spawned.is_empty(), "nothing could start");
}

#[test]
fn a_device_that_may_not_start_a_session_there_starts_no_harness() {
    let mut rig = Rig::new();
    let mut grant = serde_json::to_value(DeviceGrant::owner()).unwrap();
    grant["decisions"]["sessions.start"] = json!("deny");
    let me = rig.client_with(serde_json::from_value(grant).unwrap());
    assert_eq!(options(&mut rig, me, None), Err(-32003));
    assert!(
        rig.spawned.is_empty(),
        "the gate refused before anything started"
    );
}

#[test]
fn a_harness_nothing_holds_stops_at_its_moment_never_during_a_turn_and_opens_again() {
    let mut rig = Rig::new();
    let me = rig.client();
    let id = rig.new_session(me, "h-1");
    let first = rig.harness.unwrap();
    let prompt = json!({ "sessionId": id, "prompt": [{ "type": "text", "text": "hi" }] });
    rig.request(me, "session/prompt", prompt);
    let asked = rig.take("session/prompt");
    rig.answer(&asked, json!({ "messageId": "m-1" }));
    rig.close(me);
    at(&mut rig, 3 * IDLE_MS);
    assert_eq!(rig.stops, 0, "a turn runs with nobody watching (D6)");
    let ended =
        json!({ "sessionUpdate": "state_update", "state": "idle", "stopReason": "end_turn" });
    rig.update("h-1", &ended);
    if rig.was_asked("session/close") {
        let close = rig.take("session/close");
        rig.answer(&close, json!({}));
    }
    let free = rig.now;
    at(&mut rig, free + IDLE_MS - 1);
    assert_eq!(rig.stops, 0, "not before its moment");
    at(&mut rig, free + IDLE_MS);
    assert_eq!(
        rig.stops, 1,
        "stopped once nothing held it for its idle time"
    );
    let gone = Ended {
        code: None,
        signal: Some(15),
        stopped: true,
    };
    rig.feed(Input::Harness(first, HarnessEvent::Ended(gone)));
    let them = rig.client();
    rig.request(
        them,
        "session/resume",
        json!({ "sessionId": id, "cwd": CWD, "mcpServers": [] }),
    );
    assert_eq!(
        rig.spawned.len(),
        2,
        "the session opens again in a new process"
    );
    assert_ne!(rig.harness.unwrap(), first);
}
