//! What the daemon passes to a session's harness and what it answers itself for ACP v2's
//! `tool_call/cancel`, `terminal/cancel`, `session/options` and `session/new`'s initial
//! `configOptions`: the harness's own session id and its answer back; `-32602` for a session not
//! open; options from the picker, the harness asked only once it advertised `session.options`;
//! initial values set in order, those the session does not offer ignored. The core in process,
//! the harness answered by the test.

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

use localixd_contracts::access::{Capability, Decision, DeviceGrant};
use rig::{CWD, Rig};
use serde_json::{Value, json};

/// The harness's model and mode options, as it reports them.
fn options(model: &str) -> Value {
    json!([
        { "configId": "llm", "name": "Model", "category": "model", "type": "select", "currentValue": model, "options": [{ "value": "fast", "name": "Fast" }, { "value": "deep", "name": "Deep" }] },
        { "configId": "plan", "name": "Plan", "type": "boolean", "currentValue": false },
    ])
}

#[test]
fn a_tool_call_or_terminal_cancel_reaches_the_harness_under_its_id_and_its_answer_comes_back() {
    let mut rig = Rig::new();
    let me = rig.client();
    let id = rig.new_session(me, "h-1");
    for (method, key, item) in [
        ("tool_call/cancel", "toolCallId", "call-1"),
        ("terminal/cancel", "terminalId", "term-1"),
    ] {
        let req = rig.request(me, method, json!({ "sessionId": id, key: item }));
        let asked = rig.take(method);
        assert_eq!(asked.params, json!({ "sessionId": "h-1", key: item }));
        rig.answer(&asked, json!({}));
        assert_eq!(Rig::answer_to(&rig.drain(me), req), Ok(json!({})));
    }
    // The harness's refusal (a call it cannot stop) is the client's.
    let req = rig.request(
        me,
        "tool_call/cancel",
        json!({ "sessionId": id, "toolCallId": "done" }),
    );
    let asked = rig.take("tool_call/cancel");
    rig.refuse(&asked, -32602, "Invalid params");
    assert_eq!(Rig::answer_to(&rig.drain(me), req), Err(-32602));
}

#[test]
fn a_cancel_in_a_session_not_open_in_its_harness_is_refused_and_one_not_allowed_is_too() {
    let mut rig = Rig::new();
    let me = rig.client();
    let req = rig.request(
        me,
        "tool_call/cancel",
        json!({ "sessionId": "s-404", "toolCallId": "call-1" }),
    );
    assert_eq!(Rig::answer_to(&rig.drain(me), req), Err(-32602));
    assert!(!rig.was_asked("tool_call/cancel"));
    let id = rig.new_session(me, "h-1");
    let mut watcher = DeviceGrant::owner();
    watcher.decisions = watcher
        .decisions
        .with(Capability::SessionsCancel, Decision::Deny);
    let them = rig.client_with(watcher);
    let req = rig.request(
        them,
        "terminal/cancel",
        json!({ "sessionId": id, "terminalId": "t" }),
    );
    assert_eq!(Rig::answer_to(&rig.drain(them), req), Err(-32003));
}

#[test]
fn options_are_the_picker_from_what_was_learned_until_the_harness_offers_session_options() {
    let mut rig = Rig::new();
    let me = rig.client();
    let ask = json!({ "cwd": CWD, "_meta": { "ai.localix/harness": { "id": "fake" } } });
    // Nothing learned and the harness not started: the picker names the harness alone.
    let req = rig.request(me, "session/options", ask.clone());
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    assert_eq!(answer["configOptions"][0]["currentValue"], "fake");
    assert!(!rig.was_asked("session/options"));
    // A session there teaches its options; a harness that does not offer `session.options` is
    // still not asked.
    let made = rig.request(me, "session/new", json!({ "cwd": CWD, "mcpServers": [] }));
    let asked = rig.take("session/new");
    rig.answer(
        &asked,
        json!({ "sessionId": "h-1", "configOptions": options("deep") }),
    );
    rig.drain(me);
    let _ = made;
    let req = rig.request(me, "session/options", ask);
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    assert_eq!(answer["configOptions"][0]["currentValue"], "fake/deep");
    assert_eq!(answer["configOptions"][1]["configId"], "plan");
    assert!(!rig.was_asked("session/options"));
}

#[test]
fn a_harness_that_offers_session_options_is_asked_for_the_folder_and_its_answer_learned() {
    let mut rig = Rig::new();
    rig.harness_caps = json!({ "session": { "options": {} } });
    let me = rig.client();
    // Started once (a session), so its capabilities are known.
    rig.new_session(me, "h-1");
    let req = rig.request(me, "session/options", json!({ "cwd": CWD }));
    let asked = rig.take("session/options");
    assert_eq!(asked.params, json!({ "cwd": CWD }));
    let commands = json!([{ "name": "review", "description": "Review" }]);
    rig.answer(
        &asked,
        json!({ "configOptions": options("fast"), "availableCommands": commands }),
    );
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    assert_eq!(answer["configOptions"][0]["currentValue"], "fake/fast");
    assert_eq!(answer["availableCommands"], commands);
    assert_eq!(rig.core.sessions().len(), 1, "no session was made");
}

#[test]
fn options_of_a_session_are_its_own_and_of_one_unknown_not_found() {
    let mut rig = Rig::new();
    let me = rig.client();
    let id = rig.new_session(me, "h-1");
    let req = rig.request(
        me,
        "session/options",
        json!({ "cwd": CWD, "sessionId": id }),
    );
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    assert_eq!(answer["configOptions"][0]["configId"], "model");
    let req = rig.request(
        me,
        "session/options",
        json!({ "cwd": CWD, "sessionId": "s-404" }),
    );
    assert_eq!(Rig::answer_to(&rig.drain(me), req), Err(-32002));
}

#[test]
fn initial_values_are_set_in_order_before_the_answer_and_those_not_offered_ignored() {
    let mut rig = Rig::new();
    let me = rig.client();
    let initial = json!([
        { "configId": "model", "type": "id", "value": "fake/deep" },
        { "configId": "model", "type": "id", "value": "other/deep" },
        { "configId": "plan", "type": "boolean", "value": true },
        { "configId": "nothing", "type": "id", "value": "x" },
    ]);
    let req = rig.request(
        me,
        "session/new",
        json!({ "cwd": CWD, "mcpServers": [], "configOptions": initial }),
    );
    let asked = rig.take("session/new");
    assert_eq!(
        asked.params.get("configOptions"),
        None,
        "set in turn, not passed on"
    );
    rig.answer(
        &asked,
        json!({ "sessionId": "h-1", "configOptions": options("fast") }),
    );
    let set = rig.take("session/set_config_option");
    assert_eq!(
        set.params,
        json!({ "sessionId": "h-1", "configId": "llm", "type": "id", "value": "deep" })
    );
    rig.answer(&set, json!({ "configOptions": options("deep") }));
    let set = rig.take("session/set_config_option");
    assert_eq!(set.params["configId"], "plan");
    // A value the harness refuses is ignored, and the session is answered as it is.
    rig.refuse(&set, -32602, "no");
    assert!(!rig.was_asked("session/set_config_option"));
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    assert_eq!(answer["configOptions"][0]["currentValue"], "fake/deep");
    assert_eq!(answer["configOptions"][1]["currentValue"], false);
}
