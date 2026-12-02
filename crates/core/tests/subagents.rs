//! A subagent's own session, as the harness runs it beside the session that started it: once the
//! parent's `subagent_update` names it, what the harness says in it reaches the parent's watchers
//! under the subagent's own session id, in order with the parent's; it never ends the parent's
//! turn nor changes the parent's options, and its text is never merged with the parent's. A
//! session no subagent update named is still nobody's.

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

/// Each update a client was sent: the session it is of and its kind.
fn seen(got: &[Got]) -> Vec<(String, String)> {
    Rig::updates(got)
        .iter()
        .map(|note| {
            (
                note["sessionId"].as_str().unwrap_or_default().to_owned(),
                note["update"]["sessionUpdate"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .collect()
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
fn a_subagent_s_own_session_reaches_the_parent_s_watchers_under_its_own_id() {
    let mut rig = Rig::new();
    let me = rig.client();
    let id = rig.new_session(me, "h-1");
    rig.drain(me);
    rig.update("h-1", &state("running"));
    rig.update("h-1", &started("sub-1"));
    rig.update(
        "sub-1",
        &json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "title": "sleep 5",
            "kind": "execute", "status": "completed" }),
    );
    rig.update(
        "sub-1",
        &json!({ "sessionUpdate": "terminal_update", "terminalId": "t1", "output": "" }),
    );
    let got = rig.drain(me);
    // The parent's own updates go on as they did (its options with its first turn among them).
    let told: Vec<(String, String)> = seen(&got)
        .into_iter()
        .filter(|(_, kind)| kind != "config_option_update")
        .collect();
    assert_eq!(
        told,
        vec![
            (id.clone(), "state_update".to_owned()),
            (id, "subagent_update".to_owned()),
            ("sub-1".to_owned(), "tool_call_update".to_owned()),
            ("sub-1".to_owned(), "terminal_update".to_owned()),
        ]
    );
}

#[test]
fn a_subagent_ending_its_turn_leaves_the_parent_s_turn_running_and_its_options_unlearnt() {
    let mut rig = Rig::new();
    let me = rig.client();
    let id = rig.new_session(me, "h-1");
    rig.update("h-1", &state("running"));
    rig.update("h-1", &started("sub-1"));
    rig.drain(me);
    rig.update(
        "sub-1",
        &json!({ "sessionUpdate": "config_option_update", "configOptions": [
            { "type": "select", "configId": "model", "name": "Model", "currentValue": "haiku",
              "options": [{ "name": "Haiku", "value": "haiku" }] }] }),
    );
    rig.update("sub-1", &state("idle"));
    let got = rig.drain(me);
    assert_eq!(
        seen(&got),
        vec![("sub-1".to_owned(), "state_update".to_owned())]
    );
    assert_eq!(
        turns(&got, &id),
        Vec::<String>::new(),
        "the parent's turn goes on"
    );
    rig.update("h-1", &state("idle"));
    assert_eq!(turns(&rig.drain(me), &id), ["idle"]);
}

#[test]
fn a_subagent_s_text_is_never_merged_with_the_parent_s() {
    let mut rig = Rig::new();
    let me = rig.client();
    let id = rig.new_session(me, "h-1");
    rig.update("h-1", &started("sub-1"));
    rig.drain(me);
    rig.update("h-1", &json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "a" } }));
    rig.update("sub-1", &json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "b" } }));
    rig.tick(12);
    let sent = Rig::updates(&rig.drain(me));
    let pairs: Vec<(Value, Value)> = sent
        .iter()
        .map(|note| {
            (
                note["sessionId"].clone(),
                note["update"]["content"]["text"].clone(),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        vec![(json!(id), json!("a")), (json!("sub-1"), json!("b"))]
    );
}

#[test]
fn a_session_no_subagent_update_named_is_nobody_s() {
    let mut rig = Rig::new();
    let me = rig.client();
    rig.new_session(me, "h-1");
    rig.drain(me);
    rig.update("stray", &state("running"));
    assert_eq!(seen(&rig.drain(me)), Vec::<(String, String)>::new());
}

fn cancel(rig: &mut Rig, conn: localixd_core::ConnId, session: &str) {
    rig.feed(localixd_core::Input::from_client(
        conn,
        localixd_contracts::frame::Inbound::Notification {
            method: "session/cancel".into(),
            params: json!({ "sessionId": session }),
        },
    ));
}

/// The `session/cancel`s the harness was told, by the session each named.
fn cancels(rig: &Rig) -> Vec<String> {
    rig.notified
        .iter()
        .filter(|(method, _)| *method == "session/cancel")
        .map(|(_, params)| params["sessionId"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn a_watcher_of_the_parent_stops_a_subagent_s_work_and_nobody_else_does() {
    let mut rig = Rig::new();
    let me = rig.client();
    let other = rig.client();
    rig.new_session(me, "h-1");
    rig.update("h-1", &state("running"));
    rig.update("h-1", &started("sub-1"));
    // A client that does not watch the parent: nothing reaches the harness.
    cancel(&mut rig, other, "sub-1");
    assert_eq!(cancels(&rig), Vec::<String>::new());
    // A session nobody named a subagent's: nothing either.
    cancel(&mut rig, me, "sub-2");
    assert_eq!(cancels(&rig), Vec::<String>::new());
    // The parent's watcher: the harness is told to stop the subagent's work, not the parent's.
    cancel(&mut rig, me, "sub-1");
    assert_eq!(cancels(&rig), ["sub-1"]);
}

#[test]
fn the_messages_between_a_session_and_its_subagent_name_the_session_by_the_client_s_id() {
    let mut rig = Rig::new();
    let me = rig.client();
    let id = rig.new_session(me, "h-1");
    rig.drain(me);
    rig.update("h-1", &state("running"));
    rig.update("h-1", &started("sub-1"));
    let task = json!({ "sessionUpdate": "session_message", "messageId": "m1",
        "senderSessionId": "h-1", "recipientSessionId": "sub-1",
        "content": [{ "type": "text", "text": "Say hi" }] });
    let report = json!({ "sessionUpdate": "session_message", "messageId": "m2",
        "senderSessionId": "sub-1", "recipientSessionId": "h-1",
        "content": [{ "type": "text", "text": "hi" }] });
    rig.update("h-1", &task);
    rig.update("sub-1", &task);
    rig.update("sub-1", &report);
    rig.update("h-1", &report);
    let got = rig.drain(me);
    let ends: Vec<(String, String, String)> = Rig::updates(&got)
        .iter()
        .filter(|note| note["update"]["sessionUpdate"] == "session_message")
        .map(|note| {
            let side = |key: &str| note["update"][key].as_str().unwrap_or_default().to_owned();
            (
                note["sessionId"].as_str().unwrap_or_default().to_owned(),
                side("senderSessionId"),
                side("recipientSessionId"),
            )
        })
        .collect();
    let (parent, child) = (id, "sub-1".to_owned());
    assert_eq!(
        ends,
        vec![
            (parent.clone(), parent.clone(), child.clone()),
            (child.clone(), parent.clone(), child.clone()),
            (child.clone(), child.clone(), parent.clone()),
            (parent.clone(), child, parent),
        ]
    );
}

#[test]
fn a_subagent_a_subagent_starts_is_followed_too() {
    let mut rig = Rig::new();
    let me = rig.client();
    let id = rig.new_session(me, "h-1");
    rig.update("h-1", &state("running"));
    rig.update("h-1", &started("sub-1"));
    rig.update("sub-1", &started("sub-2"));
    rig.update("sub-2", &state("running"));
    let got = rig.drain(me);
    let told: Vec<(String, String)> = seen(&got)
        .into_iter()
        .filter(|(_, kind)| kind != "config_option_update")
        .collect();
    assert_eq!(
        told,
        vec![
            (id.clone(), "state_update".to_owned()),
            (id, "subagent_update".to_owned()),
            ("sub-1".to_owned(), "subagent_update".to_owned()),
            ("sub-2".to_owned(), "state_update".to_owned()),
        ]
    );
}
