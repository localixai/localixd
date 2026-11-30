//! A session moved to another harness by its model picker: before its first turn a model of
//! another harness moves it (same id, folder and MCP servers; the old harness's session ended; the
//! new harness's options answered), however often it is opened, and from its first turn the picker
//! offers its harness alone and refuses the rest; a harness that cannot take it, or a device that may not start a
//! session there, leaves the session as it was (`moves/refused.rs`).
//! The core in process, two or three harnesses answered by the test.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    reason = "test code: a broken expectation is the test's failure"
)]

#[path = "moves/props.rs"]
mod props;
#[path = "moves/refused.rs"]
mod refused;
#[path = "moves/remade_props.rs"]
mod remade_props;
#[path = "moves/restart.rs"]
mod restart;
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
#[path = "moves/values.rs"]
mod values;

use localixd_core::ConnId;
use rig::{CWD, Got, Rig};
use serde_json::{Value, json};

/// A harness's model select, `current` among `values`.
pub(crate) fn models(current: &str, values: &[&str]) -> Value {
    let options: Vec<Value> = values
        .iter()
        .map(|value| json!({ "value": value, "name": value }))
        .collect();
    json!({ "configId": "model", "name": "Model", "category": "model", "type": "select", "currentValue": current, "options": options })
}

fn thought() -> Value {
    json!({ "configId": "thought", "name": "Thought", "category": "thought_level", "type": "select", "currentValue": "low", "options": [{ "value": "low", "name": "Low" }, { "value": "high", "name": "High" }] })
}

/// The picker's groups, by harness id.
pub(crate) fn groups(options: &Value) -> Vec<String> {
    options[0]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["groupId"].as_str().unwrap().to_owned())
        .collect()
}

pub(crate) fn pick(rig: &mut Rig, conn: ConnId, value: &str) -> localixd_contracts::frame::ReqId {
    pick_in(rig, conn, "s-1", value)
}

pub(crate) fn pick_in(
    rig: &mut Rig,
    conn: ConnId,
    session: &str,
    value: &str,
) -> localixd_contracts::frame::ReqId {
    let params = json!({ "sessionId": session, "configId": "model", "type": "id", "value": value });
    rig.request(conn, "session/set_config_option", params)
}

pub(crate) fn prompt(rig: &mut Rig, conn: ConnId) {
    prompt_in(rig, conn, "s-1");
}

pub(crate) fn prompt_in(rig: &mut Rig, conn: ConnId, session: &str) {
    let params = json!({ "sessionId": session, "prompt": [{ "type": "text", "text": "hi" }] });
    rig.request(conn, "session/prompt", params);
}

/// A session made in `alpha` (models `fast`), with an HTTP MCP server: its answer.
pub(crate) fn made_in_alpha(rig: &mut Rig, me: ConnId) -> (Value, Value) {
    let server =
        json!({ "type": "http", "name": "docs", "url": "https://docs.example/mcp", "headers": [] });
    let req = rig.request(
        me,
        "session/new",
        json!({ "cwd": CWD, "mcpServers": [server] }),
    );
    let asked = rig.take("session/new");
    let options = json!([models("fast", &["fast"])]);
    rig.answer(
        &asked,
        json!({ "sessionId": "a-1", "configOptions": options }),
    );
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    (answer, asked.params)
}

/// beta's models (`deep`, `wide`) learned from a session started there by name, as `s-1`.
pub(crate) fn learn_beta(rig: &mut Rig, me: ConnId) {
    let named = json!({ "cwd": CWD, "mcpServers": [], "_meta": { "ai.localix/harness": { "id": "beta" } } });
    rig.request(me, "session/new", named);
    let asked = rig.take("session/new");
    assert_eq!(rig.spawned[&asked.conn], "beta");
    let options = json!([models("deep", &["deep", "wide"])]);
    rig.answer(
        &asked,
        json!({ "sessionId": "b-0", "configOptions": options }),
    );
    rig.drain(me);
}

/// The `config_option_update`s a client was sent, in order.
pub(crate) fn told_options(got: &[Got]) -> Vec<Value> {
    Rig::updates(got)
        .into_iter()
        .filter(|note| note["update"]["sessionUpdate"] == "config_option_update")
        .map(|note| note["update"]["configOptions"].clone())
        .collect()
}

#[test]
fn before_a_turn_a_model_of_another_harness_moves_the_session_there_under_its_id() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    let me = rig.client();
    let (answer, made) = made_in_alpha(&mut rig, me);
    assert_eq!(groups(&answer["configOptions"]), ["alpha", "beta"]);
    assert_eq!(
        answer["configOptions"][0]["options"][1]["options"],
        json!([{ "value": "beta", "name": "Beta" }])
    );
    let req = pick(&mut rig, me, "beta");
    let asked = rig.take("session/new");
    assert_eq!(asked.params, made, "the same folder and MCP servers");
    assert_eq!(rig.spawned[&asked.conn], "beta");
    let options = json!([models("deep", &["deep", "wide"]), thought()]);
    rig.answer(
        &asked,
        json!({ "sessionId": "b-1", "configOptions": options }),
    );
    let close = rig.take("session/close");
    assert_eq!(
        (rig.spawned[&close.conn].as_str(), close.params),
        ("alpha", json!({ "sessionId": "a-1" }))
    );
    let got = rig.drain(me);
    let answer = Rig::answer_to(&got, req).unwrap();
    let options = &answer["configOptions"];
    assert_eq!(options[0]["currentValue"], "beta/deep");
    assert_eq!(groups(options), ["beta", "alpha"], "still before a turn");
    assert_eq!(options[1], thought(), "the new harness's own options");
    let record = &rig.records["s-1"];
    assert_eq!(
        (record.harness.as_str(), record.harness_session.as_str()),
        ("beta", "b-1")
    );
    let changed = |got: &[Got]| {
        got.iter()
            .filter_map(|got| {
                if let Got::Note("_ai.localix/sessions/changed", changed) = got {
                    return Some(changed.clone());
                }
                None
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        changed(&got),
        Vec::<Value>::new(),
        "not listed before a turn"
    );
    // Its first turn: in beta's session, listed there, and from now on the picker offers beta
    // alone.
    prompt(&mut rig, me);
    let put = rig.take("session/prompt");
    assert_eq!(
        (rig.spawned[&put.conn].as_str(), &put.params["sessionId"]),
        ("beta", &json!("b-1"))
    );
    let got = rig.drain(me);
    let changed = changed(&got);
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(
        (&changed[0]["op"], &changed[0]["sessionId"]),
        (&json!("created"), &json!("s-1"))
    );
    assert_eq!(
        changed[0]["session"]["_meta"]["ai.localix/harness"]["id"],
        "beta"
    );
    let told = told_options(&got);
    assert_eq!(groups(told.last().unwrap()), ["beta"]);
    let req = pick(&mut rig, me, "alpha/fast");
    assert_eq!(Rig::answer_to(&rig.drain(me), req), Err(-32602));
    assert!(!rig.was_asked("session/new"));
}

#[test]
fn a_chosen_model_is_set_in_the_harness_moved_to() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    let me = rig.client();
    learn_beta(&mut rig, me);
    let (answer, _) = made_in_alpha(&mut rig, me);
    assert_eq!(answer["sessionId"], "s-2");
    let values = &answer["configOptions"][0]["options"][1]["options"];
    assert_eq!(values[1]["value"], "beta/wide");
    let params =
        json!({ "sessionId": "s-2", "configId": "model", "type": "id", "value": "beta/wide" });
    let req = rig.request(me, "session/set_config_option", params);
    let asked = rig.take("session/new");
    rig.answer(
        &asked,
        json!({ "sessionId": "b-2", "configOptions": [models("deep", &["deep", "wide"])] }),
    );
    let set = rig.take("session/set_config_option");
    assert_eq!(
        set.params,
        json!({ "sessionId": "b-2", "configId": "model", "type": "id", "value": "wide" })
    );
    rig.answer(
        &set,
        json!({ "configOptions": [models("wide", &["deep", "wide"])] }),
    );
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    assert_eq!(answer["configOptions"][0]["currentValue"], "beta/wide");
}

#[test]
fn a_session_with_no_turn_resumed_offers_every_harness_until_a_turn_narrows_it_for_all() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    let (one, two) = (rig.client(), rig.client());
    made_in_alpha(&mut rig, one);
    // Its harness keeps nothing of it yet: opened again, it may still move.
    let params = json!({ "sessionId": "s-1", "cwd": CWD, "mcpServers": [] });
    let req = rig.request(two, "session/resume", params);
    let answer = Rig::answer_to(&rig.drain(two), req).unwrap();
    assert_eq!(groups(&answer["configOptions"]), ["alpha", "beta"]);
    // Its first turn: every watcher hears its picker offer its harness alone.
    prompt(&mut rig, one);
    let put = rig.take("session/prompt");
    rig.answer(&put, json!({ "messageId": "m-1" }));
    let told = told_options(&rig.drain(two));
    assert_eq!(groups(told.last().unwrap()), ["alpha"]);
    let req = pick(&mut rig, two, "beta");
    assert_eq!(Rig::answer_to(&rig.drain(two), req), Err(-32602));
    let req = pick(&mut rig, two, "alpha/fast");
    let set = rig.take("session/set_config_option");
    rig.answer(
        &set,
        json!({ "configOptions": [models("fast", &["fast"])] }),
    );
    assert!(Rig::answer_to(&rig.drain(two), req).is_ok());
}

#[test]
fn a_session_closed_while_it_moved_is_not_kept_in_the_new_harness() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    let me = rig.client();
    made_in_alpha(&mut rig, me);
    let req = pick(&mut rig, me, "beta");
    let asked = rig.take("session/new");
    rig.request(me, "session/close", json!({ "sessionId": "s-1" }));
    let closed = rig.take("session/close");
    assert_eq!(rig.spawned[&closed.conn], "alpha");
    rig.answer(&closed, json!({}));
    rig.answer(&asked, json!({ "sessionId": "b-1", "configOptions": [] }));
    let close = rig.take("session/close");
    assert_eq!(
        (rig.spawned[&close.conn].as_str(), close.params),
        ("beta", json!({ "sessionId": "b-1" }))
    );
    assert!(Rig::answer_to(&rig.drain(me), req).is_err());
    assert_eq!(rig.records["s-1"].harness.as_str(), "alpha");
}
