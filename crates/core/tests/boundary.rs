//! The `_meta` boundary through the whole core (D4): whatever a client sends, no key but the
//! spec's trace keys reaches a harness, at any depth; whatever a harness sends, none of its own
//! keys and no `ai.localix/*` key of its making reaches a client: what a client is shown under
//! `ai.localix/*` is the daemon's alone.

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

use localixd_core::access::boundary::TRACE_KEYS;
use rig::{CWD, Got, Rig};
use serde_json::{Value, json};

/// Every key of every `_meta` in `value`, at any depth.
fn meta_keys(value: &Value, keys: &mut Vec<String>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| meta_keys(item, keys)),
        Value::Object(object) => {
            if let Some(Value::Object(meta)) = object.get("_meta") {
                keys.extend(meta.keys().cloned());
            }
            object.values().for_each(|item| meta_keys(item, keys));
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// A `_meta` a client or a harness fills with what must not cross: its own keys, ours, and one
/// the spec lets through. A harness speaks for one that is not it.
fn loaded(own: &str) -> Value {
    with_harness(own, "elsewhere")
}

/// The same, naming `harness` (a client's `session/new` picks the one that runs).
fn with_harness(own: &str, harness: &str) -> Value {
    json!({
        "traceparent": "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01",
        own: { "steer": true },
        "ai.localix/turn": { "state": "running" },
        "ai.localix/harness": { "id": harness, "name": "Elsewhere" },
    })
}

/// The keys of every `_meta` the harness was sent so far.
fn sent_keys(rig: &Rig) -> Vec<String> {
    let mut keys = Vec::new();
    rig.asked
        .iter()
        .for_each(|asked| meta_keys(&asked.params, &mut keys));
    rig.notified
        .iter()
        .for_each(|(_, params)| meta_keys(params, &mut keys));
    keys
}

/// Everything a client was sent, as one value.
fn shown(got: &[Got]) -> Value {
    let frames = got.iter().map(|got| match got {
        Got::Answer(_, Ok(result)) => result.clone(),
        Got::Note(_, params) | Got::Ask(_, _, params) => params.clone(),
        Got::Answer(_, Err(_)) | Got::Withdraw(_) => Value::Null,
    });
    Value::Array(frames.collect())
}

#[test]
fn no_key_of_ours_or_a_clients_reaches_a_harness() {
    let mut rig = Rig::new();
    let laptop = rig.client();
    let meta = with_harness("client/key", "fake");
    let new = json!({ "cwd": CWD, "mcpServers": [], "_meta": meta });
    let req = rig.request(laptop, "session/new", new);
    let asked = rig.take("session/new");
    let keys = {
        let mut keys = Vec::new();
        meta_keys(&asked.params, &mut keys);
        keys
    };
    assert!(
        keys.iter().all(|key| TRACE_KEYS.contains(&key.as_str())),
        "{keys:?}"
    );
    rig.answer(
        &asked,
        json!({ "sessionId": "theirs-1", "configOptions": [] }),
    );
    let made = Rig::answer_to(&rig.drain(laptop), req).unwrap();
    let block = json!({ "type": "text", "text": "hi", "_meta": loaded("client/block") });
    let prompt = json!({ "sessionId": made["sessionId"], "prompt": [block], "_meta": loaded("client/prompt") });
    rig.request(laptop, "session/prompt", prompt);
    assert!(
        rig.was_asked("session/prompt"),
        "the prompt reached the harness"
    );
    let keys = sent_keys(&rig);
    assert!(
        keys.iter().all(|key| TRACE_KEYS.contains(&key.as_str())),
        "{keys:?}"
    );
    assert!(
        keys.len() >= 2,
        "the prompt's trace keys crossed at every depth: {keys:?}"
    );
}

#[test]
fn no_key_a_harness_made_reaches_a_client() {
    let mut rig = Rig::new();
    let laptop = rig.client();
    let req = rig.request(
        laptop,
        "session/new",
        json!({ "cwd": CWD, "mcpServers": [] }),
    );
    let asked = rig.take("session/new");
    let option = json!({
        "configId": "mode", "name": "Mode", "type": "select", "currentValue": "ask",
        "options": [{ "value": "ask", "name": "Ask", "_meta": loaded("theirs/value") }],
        "_meta": loaded("theirs/option"),
    });
    let made = json!({ "sessionId": "theirs-1", "configOptions": [option], "_meta": loaded("theirs/new") });
    rig.answer(&asked, made);
    let chunk = json!({
        "sessionUpdate": "agent_message_chunk",
        "content": { "type": "text", "text": "hello", "_meta": loaded("theirs/block") },
        "_meta": loaded("theirs/update"),
    });
    rig.update("theirs-1", &chunk);
    let got = rig.drain(laptop);
    assert!(
        Rig::answer_to(&got, req).is_ok(),
        "the session was made: {got:?}"
    );
    let text = shown(&got).to_string();
    for made_up in ["theirs/", "steer", "elsewhere", "Elsewhere"] {
        assert!(
            !text.contains(made_up),
            "{made_up} reached the client: {text}"
        );
    }
    assert!(
        text.contains("hello"),
        "the update itself still reached the client: {text}"
    );
    assert!(text.contains("traceparent"), "the trace keys cross: {text}");
}
