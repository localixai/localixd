//! A question a subagent asks in its own session: the daemon puts it to the watchers of the
//! session that started the subagent, under the subagent's own session id, the parent's turn waits
//! on it, and the first answer goes back to the harness. A question of a session no subagent update
//! named is still answered as cancelled at once.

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
#[path = "sessions/updates.rs"]
#[allow(
    dead_code,
    reason = "shared by several test targets, each using part of it"
)]
mod updates;

use rig::{Got, Rig};
use serde_json::{Value, json};
use updates::state;

fn started(child: &str) -> Value {
    json!({ "sessionUpdate": "subagent_update", "sessionId": child, "title": "Say hi",
        "description": "general-purpose", "state": { "state": "running", "background": [] } })
}

/// The turn states the session list told a client of `id`, in order.
fn turns(got: &[Got], id: &str) -> Vec<String> {
    got.iter()
        .filter_map(|got| match got {
            Got::Note(method, note)
                if method.ends_with("sessions/changed") && note["sessionId"] == id =>
            {
                note["session"]["_meta"]["ai.localix/turn"]["state"]
                    .as_str()
                    .map(str::to_owned)
            }
            Got::Answer(..) | Got::Note(..) | Got::Ask(..) | Got::Withdraw(_) => None,
        })
        .collect()
}

#[test]
fn a_question_a_subagent_s_session_asks_goes_to_the_parent_s_watchers_and_their_answer_back() {
    let mut rig = Rig::new();
    let me = rig.client();
    let id = rig.new_session(me, "h-1");
    rig.update("h-1", &state("running"));
    rig.update("h-1", &started("sub-1"));
    rig.drain(me);
    rig.harness_request(
        7,
        "session/request_permission",
        json!({ "sessionId": "sub-1", "title": "Run mkdir?",
            "options": [{ "optionId": "yes", "name": "Yes", "kind": "allow_once" }] }),
    );
    let got = rig.drain(me);
    let (ask, params) = got
        .iter()
        .find_map(|got| match got {
            Got::Ask(ask, _, params) => Some((*ask, params.clone())),
            Got::Answer(..) | Got::Note(..) | Got::Withdraw(_) => None,
        })
        .unwrap();
    // It keeps the subagent's id, the one its updates came under.
    assert_eq!(params["sessionId"], "sub-1");
    assert!(
        !rig.harness_answers
            .contains_key(&localixd_contracts::frame::ReqId::new(7))
    );
    // The parent's turn now waits on the person.
    assert!(
        turns(&got, &id)
            .last()
            .is_some_and(|state| state == "waiting")
    );
    let chosen = json!({ "outcome": { "outcome": "selected", "optionId": "yes" } });
    rig.answer_ask(me, ask, chosen.clone());
    assert_eq!(
        rig.harness_answers
            .get(&localixd_contracts::frame::ReqId::new(7)),
        Some(&Ok(chosen))
    );
}

#[test]
fn a_question_of_a_session_nobody_named_is_still_answered_cancelled() {
    let mut rig = Rig::new();
    let me = rig.client();
    rig.new_session(me, "h-1");
    rig.harness_request(
        8,
        "session/request_permission",
        json!({ "sessionId": "stranger", "title": "Run rm?",
            "options": [{ "optionId": "yes", "name": "Yes", "kind": "allow_once" }] }),
    );
    assert_eq!(
        rig.harness_answers
            .get(&localixd_contracts::frame::ReqId::new(8)),
        Some(&Ok(json!({ "outcome": { "outcome": "cancelled" } })))
    );
}
