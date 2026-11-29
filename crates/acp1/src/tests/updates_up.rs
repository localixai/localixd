//! A v1 harness's `session/update` kinds for the v2 core.

use super::rig::{self, note, update};
use serde_json::{Value, json};

/// The v2 update one v1 update becomes, checked against v2's schema.
fn said(harness: &mut crate::HarnessV1, change: Value) -> (Option<Value>, usize) {
    let step = harness.from_harness(note("session/update", update("s1", change)));
    rig::checked_from_harness(&step, None);
    (rig::updates_to_core(&step.on).pop(), step.lost.len())
}

fn chunk(kind: &str, text: &str) -> Value {
    json!({ "sessionUpdate": kind, "content": { "type": "text", "text": text } })
}

#[test]
fn chunks_get_one_message_id_per_run_of_a_kind() {
    let mut harness = rig::harness(json!({}));
    let id = |said: (Option<Value>, usize)| said.0.unwrap()["messageId"].clone();
    let a = id(said(&mut harness, chunk("agent_message_chunk", "a")));
    let b = id(said(&mut harness, chunk("agent_message_chunk", "b")));
    assert_eq!(a, b);
    let thought = id(said(&mut harness, chunk("agent_thought_chunk", "t")));
    assert_ne!(thought, a);
    let c = id(said(&mut harness, chunk("agent_message_chunk", "c")));
    assert_ne!(c, a, "another kind came between");
    let mut own = chunk("agent_message_chunk", "d");
    own["messageId"] = json!("theirs");
    assert_eq!(id(said(&mut harness, own)), json!("theirs"));
    assert!(
        a.as_str()
            .is_some_and(|id| id.starts_with(crate::ids::PREFIX))
    );
}

#[test]
fn a_tool_call_is_an_upsert_with_its_v1_content_carried() {
    let mut harness = rig::harness(json!({}));
    let call = json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Edit", "kind": "edit", "status": "pending",
        "content": [
            { "type": "diff", "path": "/a", "oldText": "x", "newText": "y" },
            { "type": "diff", "path": "/b", "newText": "y" },
            { "type": "terminal", "terminalId": "term" },
        ],
        "locations": [{ "path": "/a", "line": 0 }] });
    let (said, lost) = said(&mut harness, call);
    let said = said.unwrap();
    assert_eq!(said["sessionUpdate"], "tool_call_update");
    assert_eq!(
        said["content"],
        json!([
            { "type": "diff", "changes": [{ "operation": "modify", "path": "/a" }] },
            { "type": "diff", "changes": [{ "operation": "add", "path": "/b" }] },
        ])
    );
    assert_eq!(said["locations"], json!([{ "path": "/a" }]));
    assert_eq!(lost, 4, "two diffs, a terminal, line 0");
    let patch = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "title": null, "status": "completed" });
    let (said, _) = self::said(&mut harness, patch);
    assert_eq!(
        said.unwrap(),
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed" })
    );
}

#[test]
fn the_legacy_plan_is_one_plan_per_session() {
    let mut harness = rig::harness(json!({}));
    let plan = json!({ "sessionUpdate": "plan", "entries": [{ "content": "a", "priority": "low", "status": "pending" }] });
    let first = said(&mut harness, plan.clone()).0.unwrap();
    let second = said(&mut harness, plan).0.unwrap();
    assert_eq!(first["sessionUpdate"], "plan_update");
    assert_eq!(first["plan"]["type"], "items");
    assert_eq!(first["plan"]["planId"], second["plan"]["planId"]);
}

#[test]
fn modes_options_and_commands_take_v2_forms() {
    let mut harness = rig::harness(json!({}));
    let lone = json!({ "sessionUpdate": "current_mode_update", "currentModeId": "code" });
    assert_eq!(
        said(&mut harness, lone.clone()),
        (None, 1),
        "no mode option known"
    );
    let options = json!({ "sessionUpdate": "config_option_update", "configOptions": [{
        "id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": "ask",
        "options": [{ "group": "g", "name": "G", "options": [{ "value": "ask", "name": "Ask" }, { "value": "code", "name": "Code" }] }],
    }] });
    let said_options = said(&mut harness, options).0.unwrap();
    assert_eq!(said_options["configOptions"][0]["configId"], "mode");
    assert_eq!(
        said_options["configOptions"][0]["options"][0]["groupId"],
        "g"
    );
    let moved = said(&mut harness, lone).0.unwrap();
    assert_eq!(moved["sessionUpdate"], "config_option_update");
    assert_eq!(moved["configOptions"][0]["currentValue"], "code");
    let commands = json!({ "sessionUpdate": "available_commands_update", "availableCommands": [{ "name": "a", "description": "A", "input": { "hint": "h" } }] });
    let said_commands = said(&mut harness, commands).0.unwrap();
    assert_eq!(
        said_commands["availableCommands"],
        json!([{ "type": "command", "name": "a", "description": "A", "input": { "type": "text", "hint": "h" } }])
    );
}

#[test]
fn the_kinds_both_versions_share_pass() {
    let mut harness = rig::harness(json!({}));
    for change in [
        json!({ "sessionUpdate": "usage_update", "used": 1, "size": 2 }),
        json!({ "sessionUpdate": "session_info_update", "title": "t" }),
        json!({ "sessionUpdate": "notice", "severity": "warning", "title": "x" }),
        json!({ "sessionUpdate": "plan_removed", "planId": "p" }),
        json!({ "sessionUpdate": "compaction_update", "compactionId": "c", "status": "in_progress" }),
        json!({ "sessionUpdate": "session_message", "messageId": "m", "content": [{ "type": "text", "text": "x" }] }),
        json!({ "sessionUpdate": "subagent_update", "sessionId": "child" }),
    ] {
        assert_eq!(said(&mut harness, change.clone()).0, Some(change));
    }
}
