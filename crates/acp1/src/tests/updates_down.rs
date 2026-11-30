//! The core's v2 `session/update` kinds for a v1 client.

use super::rig::{self, update};
use localixd_contracts::frame::ToClient;
use serde_json::{Value, json};

/// The v1 updates one v2 update becomes, each checked against v1's schema.
fn said(client: &mut crate::ClientV1, change: Value) -> (Vec<Value>, usize) {
    let step = client.to_client(ToClient::Notify {
        method: "session/update",
        params: update("s1", change),
    });
    rig::checked_to_client(&step, None);
    (rig::updates_to_client(&step.on), step.lost.len())
}

#[test]
fn a_whole_message_is_one_chunk_per_block_and_an_empty_one_nothing() {
    let mut client = rig::client(json!({}));
    let message = json!({ "sessionUpdate": "agent_message", "messageId": "m1", "content": [
        { "type": "text", "text": "a" }, { "type": "_widget", "x": 1 }, { "type": "text", "text": "b" },
    ] });
    let (said, lost) = said(&mut client, message);
    assert_eq!(said.len(), 2);
    assert_eq!(
        said[1],
        json!({ "sessionUpdate": "agent_message_chunk", "messageId": "m1", "content": { "type": "text", "text": "b" } })
    );
    assert_eq!(lost, 1, "the unknown block");
    let (said, lost) = self::said(
        &mut client,
        json!({ "sessionUpdate": "user_message", "messageId": "u", "content": null }),
    );
    assert_eq!(said, Vec::<Value>::new());
    assert_eq!(lost, 1);
}

#[test]
fn a_tool_call_is_created_once_then_patched() {
    let mut client = rig::client(json!({}));
    let first = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "kind": "_magic", "status": "paused", "capabilities": { "cancel": {} } });
    let (said, _) = said(&mut client, first);
    assert_eq!(
        said,
        vec![
            json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "t1", "kind": "other", "status": "pending" })
        ]
    );
    let later = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "title": null, "status": "cancelled",
        "content": [{ "type": "diff", "changes": [{ "operation": "modify", "path": "/a" }], "patch": { "format": "git_patch", "text": "diff --git /a /a" } },
                    { "type": "terminal", "terminalId": "x" }],
        "locations": [{ "path": "/a", "line": 3 }] });
    let (said, lost) = self::said(&mut client, later);
    assert_eq!(said[0]["sessionUpdate"], "tool_call_update");
    assert_eq!(said[0]["status"], "failed");
    assert!(said[0].get("title").is_none(), "a null clear is left out");
    assert_eq!(
        said[0]["content"],
        json!([{ "type": "content", "content": { "type": "text", "text": "diff --git /a /a" } }])
    );
    assert_eq!(lost, 3, "the clear, the diff, the terminal");
}

#[test]
fn content_chunks_are_said_as_the_whole_content_so_far() {
    let mut client = rig::client(json!({}));
    let chunk = |text: &str| {
        json!({ "sessionUpdate": "tool_call_content_chunk", "toolCallId": "t2",
        "content": { "type": "content", "content": { "type": "text", "text": text } } })
    };
    let (said, _) = said(&mut client, chunk("a"));
    assert_eq!(said[0]["sessionUpdate"], "tool_call");
    let (said, _) = self::said(&mut client, chunk("b"));
    assert_eq!(said[0]["sessionUpdate"], "tool_call_update");
    assert_eq!(said[0]["content"].as_array().map(Vec::len), Some(2));
    let diff = json!({ "sessionUpdate": "tool_call_content_chunk", "toolCallId": "t2",
        "content": { "type": "diff", "changes": [{ "operation": "move", "oldPath": "/a", "path": "/b" }] } });
    let (said, _) = self::said(&mut client, diff);
    assert_eq!(said[0]["content"][2]["content"]["text"], "move /a -> /b");
}

#[test]
fn plans_are_operations_with_the_capability_and_the_checklist_without() {
    let plan = json!({ "sessionUpdate": "plan_update", "plan": { "type": "items", "planId": "p", "entries": [
        { "content": "a", "priority": "high", "status": "pending" },
        { "content": "b", "priority": "high", "status": "cancelled" },
    ] } });
    let (said, lost) = said(&mut rig::client(json!({})), plan.clone());
    assert_eq!(
        said,
        vec![
            json!({ "sessionUpdate": "plan", "entries": [{ "content": "a", "priority": "high", "status": "pending" }] })
        ]
    );
    assert_eq!(lost, 1);
    let mut planner = rig::client(json!({ "plan": {} }));
    let (said, _) = self::said(&mut planner, plan);
    assert_eq!(said[0]["sessionUpdate"], "plan_update");
    let (said, _) = self::said(
        &mut planner,
        json!({ "sessionUpdate": "plan_removed", "planId": "p" }),
    );
    assert_eq!(said[0]["sessionUpdate"], "plan_removed");
    let markdown = json!({ "sessionUpdate": "plan_update", "plan": { "type": "markdown", "planId": "q", "content": "# x" } });
    assert_eq!(
        self::said(&mut rig::client(json!({})), markdown).0,
        Vec::<Value>::new()
    );
    let (said, _) = self::said(
        &mut rig::client(json!({})),
        json!({ "sessionUpdate": "plan_removed", "planId": "p" }),
    );
    assert_eq!(
        said,
        vec![json!({ "sessionUpdate": "plan", "entries": [] })]
    );
}

#[test]
fn options_are_renamed_and_a_mode_change_said_as_modes_too() {
    let mut client = rig::client(json!({}));
    let options = |mode: &str| {
        json!({ "sessionUpdate": "config_option_update", "configOptions": [{
        "configId": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": mode,
        "options": [{ "groupId": "g", "name": "G", "options": [{ "value": "ask", "name": "Ask" }, { "value": "code", "name": "Code" }] }],
    }] })
    };
    let (said, _) = said(&mut client, options("ask"));
    assert_eq!(said[0]["configOptions"][0]["id"], "mode");
    assert_eq!(said[0]["configOptions"][0]["options"][0]["group"], "g");
    assert_eq!(
        said[1],
        json!({ "sessionUpdate": "current_mode_update", "currentModeId": "ask" })
    );
    let (said, _) = self::said(&mut client, options("ask"));
    assert_eq!(said.len(), 1, "unchanged: no mode update");
    let (said, _) = self::said(&mut client, options("code"));
    assert_eq!(said[1]["currentModeId"], "code");
}

#[test]
fn commands_lose_their_tags_and_unknown_kinds() {
    let commands = json!({ "sessionUpdate": "available_commands_update", "availableCommands": [
        { "type": "command", "name": "a", "description": "A", "input": { "type": "text", "hint": "h" } },
        { "type": "skill", "name": "s", "description": "S" },
        { "type": "command", "name": "b", "description": "B", "input": { "type": "_rich" } },
    ] });
    let (said, lost) = said(&mut rig::client(json!({})), commands);
    assert_eq!(
        said[0]["availableCommands"],
        json!([
            { "name": "a", "description": "A", "input": { "hint": "h" } }, { "name": "b", "description": "B" },
        ])
    );
    assert_eq!(lost, 2);
}

#[test]
fn what_v1_lacks_or_was_not_advertised_is_not_said() {
    let mut client = rig::client(json!({}));
    for change in [
        json!({ "sessionUpdate": "state_update", "state": "running" }),
        json!({ "sessionUpdate": "replay_complete" }),
        json!({ "sessionUpdate": "terminal_output_chunk", "terminalId": "t", "data": "eA==" }),
        json!({ "sessionUpdate": "cursor_update", "cursor": "c" }),
        json!({ "sessionUpdate": "notice", "severity": "info", "title": "x" }),
        json!({ "sessionUpdate": "subagent_update", "sessionId": "c" }),
        json!({ "sessionUpdate": "compaction_update", "compactionId": "c", "status": "completed" }),
        json!({ "sessionUpdate": "_ours", "x": 1 }),
    ] {
        assert!(said(&mut client, change.clone()).0.is_empty(), "{change}");
    }
    let mut full =
        rig::client(json!({ "subagents": {}, "session": { "notices": {}, "compaction": {} } }));
    for change in [
        json!({ "sessionUpdate": "notice", "severity": "info", "title": "x" }),
        json!({ "sessionUpdate": "subagent_update", "sessionId": "c", "state": { "state": "idle", "stopReason": "end_turn" } }),
        json!({ "sessionUpdate": "compaction_update", "compactionId": "c", "status": "completed" }),
        json!({ "sessionUpdate": "usage_update", "used": 1, "size": 2 }),
        json!({ "sessionUpdate": "session_info_update", "title": "t" }),
    ] {
        assert_eq!(said(&mut full, change.clone()).0.len(), 1, "{change}");
    }
    let summary_only =
        json!({ "sessionUpdate": "compaction_update", "compactionId": "c", "summary": [] });
    assert!(
        said(&mut full, summary_only).0.is_empty(),
        "v1 needs the status"
    );
}

/// A v2 update of session `session` said to a v1 client, as the v1 updates it becomes.
fn said_of(client: &mut crate::ClientV1, session: &str, change: Value) -> Vec<Value> {
    let step = client.to_client(ToClient::Notify {
        method: "session/update",
        params: update(session, change),
    });
    rig::checked_to_client(&step, None);
    rig::updates_to_client(&step.on)
}

#[test]
fn a_subagent_s_own_session_reaches_only_a_client_that_takes_subagents() {
    let started = json!({ "sessionUpdate": "subagent_update", "sessionId": "sub",
        "title": "Say hi", "state": { "state": "running", "background": [] } });
    let step = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "title": "sleep 10",
        "status": "completed" });
    // Without the capability the client never heard of the subagent: nothing of its session.
    let mut plain = rig::client(json!({}));
    assert_eq!(
        said_of(&mut plain, "s1", started.clone()),
        Vec::<Value>::new()
    );
    assert_eq!(
        said_of(&mut plain, "sub", step.clone()),
        Vec::<Value>::new()
    );
    assert_eq!(
        said_of(&mut plain, "s1", step.clone()).len(),
        1,
        "the client's own goes on"
    );
    // With it, the subagent's session goes on under its own id.
    let mut taking = rig::client(json!({ "subagents": {} }));
    assert_eq!(said_of(&mut taking, "s1", started).len(), 1);
    assert_eq!(said_of(&mut taking, "sub", step).len(), 1);
}
