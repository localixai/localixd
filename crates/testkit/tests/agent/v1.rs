//! The fake agent's stable ACP v1 lane (`FAKE_AGENT_ACP=1`): what it answers and says, in v1's
//! shapes, with every message both ways held to the vendored `v1.schema.json` (`Client::v1`). The
//! v1 pages it follows are named beside each test.

use crate::client::Client;
use serde_json::{Value, json};

/// `initialize` as a v1 client sends it, asking `version`, with `capabilities`.
fn initialize(client: &mut Client, version: u64, capabilities: &Value) -> Value {
    let info = json!({ "name": "test", "version": "0" });
    let params = json!({ "protocolVersion": version, "clientCapabilities": capabilities, "clientInfo": info });
    client.result("initialize", params)
}

/// An initialized v1 fake with `capabilities` and a session in `/tmp`: the session's id and the
/// answer that made it.
fn open(capabilities: &Value) -> (Client, String, Value) {
    let mut client = Client::v1(&[]);
    initialize(&mut client, 1, capabilities);
    let made = client.result("session/new", json!({ "cwd": "/tmp", "mcpServers": [] }));
    let id = made["sessionId"].as_str().unwrap().to_owned();
    (client, id, made)
}

/// A prompt's whole answer, read once every update before it came.
fn prompted(client: &mut Client, session: &str, text: &str) -> Value {
    let id = client.prompt(session, text);
    client.answer(id)
}

/// The ids of a list of options or modes.
fn ids<'a>(list: &'a Value, key: &str) -> Vec<&'a str> {
    let all = list.as_array().map_or(&[][..], Vec::as_slice);
    all.iter().filter_map(|one| one[key].as_str()).collect()
}

/// v1 initialization, "Version negotiation": a v1 agent answers 1 to a request of 1 and to a
/// later one, with its capabilities, its name and no sign-in.
#[test]
fn initialize_answers_one_to_any_version_with_v1_capabilities() {
    for asked in [1, 2] {
        let mut client = Client::v1(&[]);
        let answer = initialize(&mut client, asked, &json!({}));
        assert_eq!(answer["protocolVersion"], 1, "asked {asked}");
        assert_eq!(answer["agentInfo"]["name"], "fake");
        let capabilities = &answer["agentCapabilities"];
        assert_eq!(capabilities["loadSession"], true);
        assert_eq!(capabilities["promptCapabilities"]["image"], true);
        let sessions = &capabilities["sessionCapabilities"];
        for one in ["list", "resume", "close", "delete"] {
            assert_eq!(sessions[one], json!({}), "{one}: {answer}");
        }
        assert_eq!(answer["authMethods"], json!([]));
    }
    let mut client = Client::v1(&[("FAKE_AGENT_AUTH", "1")]);
    let answer = initialize(&mut client, 1, &json!({}));
    assert_eq!(answer["authMethods"][0]["id"], "login");
    assert_eq!(answer["agentCapabilities"]["auth"]["logout"], json!({}));
}

/// v1 session config options, "Relationship to session modes" and "Boolean config options":
/// the options by `id`, the modes in step with the mode option, the boolean only to a client
/// that takes one.
#[test]
fn a_new_session_has_modes_and_v1_options_in_step() {
    let (_client, _, made) = open(&json!({}));
    assert_eq!(ids(&made["configOptions"], "id"), ["model", "mode"]);
    assert_eq!(made["modes"]["currentModeId"], "ask");
    assert_eq!(ids(&made["modes"]["availableModes"], "id"), ["ask", "code"]);
    let booleans = json!({ "session": { "configOptions": { "boolean": {} } } });
    let (_client, _, made) = open(&booleans);
    assert_eq!(
        ids(&made["configOptions"], "id"),
        ["model", "mode", "think"]
    );
}

/// v1 prompt turn: the updates come, chunks without a message id, then the answer
/// `{stopReason}` ends the turn; no state, no user message.
#[test]
fn a_prompt_is_answered_with_its_stop_reason_after_its_updates() {
    let (mut client, session, _) = open(&json!({}));
    let answer = prompted(&mut client, &session, "say hello there");
    assert_eq!(answer["result"], json!({ "stopReason": "end_turn" }));
    assert_eq!(
        client.kinds(&session),
        [
            "session_info_update",
            "agent_message_chunk",
            "agent_message_chunk"
        ]
    );
    assert!(
        client
            .of(&session)
            .all(|update| update.get("messageId").is_none())
    );
    assert_eq!(client.text(&session, "agent"), "hello there");
}

/// v1 prompt turn, "Reporting tool calls" and "Updating": a `tool_call`, then updates; the
/// streamed output said with the content so far.
#[test]
fn a_tool_call_is_said_then_updated() {
    let (mut client, session, _) = open(&json!({}));
    prompted(&mut client, &session, "tool");
    let calls: Vec<&Value> = client.of(&session).skip(1).collect();
    let kinds: Vec<&Value> = calls.iter().map(|one| &one["sessionUpdate"]).collect();
    assert_eq!(
        kinds,
        [
            "tool_call",
            "tool_call_update",
            "tool_call_update",
            "tool_call_update"
        ]
    );
    assert_eq!(calls[0]["title"], "Run ls");
    // `pending` is a tool call's default, which the SDK leaves out (v1 schema `ToolCall`).
    assert!(
        calls[0]
            .get("status")
            .is_none_or(|status| status == "pending")
    );
    assert_eq!(calls[0]["rawInput"], json!({ "command": "ls" }));
    assert_eq!(calls[2]["content"][0]["content"]["text"], "a.txt");
    assert_eq!(calls[3]["status"], "completed");
}

/// v1 prompt turn, "Diffs": an edit is `{path, oldText, newText}`; a plan is the legacy `plan`
/// (v1 initialization, "Plan operations").
#[test]
fn an_edit_is_a_v1_diff_and_a_plan_the_legacy_plan() {
    let (mut client, session, _) = open(&json!({}));
    prompted(&mut client, &session, "edit");
    let edit = client.of(&session).last().unwrap().clone();
    assert_eq!(edit["sessionUpdate"], "tool_call");
    let diff = &edit["content"][0];
    assert_eq!(diff["type"], "diff");
    assert_eq!(diff["path"], "/tmp/a.txt");
    assert_eq!(
        (&diff["oldText"], &diff["newText"]),
        (&json!("old\n"), &json!("new\n"))
    );
    prompted(&mut client, &session, "plan");
    let plan = client.of(&session).last().unwrap().clone();
    assert_eq!(plan["sessionUpdate"], "plan");
    assert_eq!(plan["entries"].as_array().map(Vec::len), Some(2));
}

/// v1 initialization, "Session notices": a notice only to a client that takes them.
#[test]
fn a_notice_only_to_a_client_that_takes_notices() {
    let (mut client, session, _) = open(&json!({}));
    prompted(&mut client, &session, "notice");
    assert!(!client.kinds(&session).contains(&"notice".to_owned()));
    let (mut client, session, _) = open(&json!({ "session": { "notices": {} } }));
    prompted(&mut client, &session, "notice");
    assert!(client.kinds(&session).contains(&"notice".to_owned()));
}

/// v1 schema `RequestPermissionRequest`: the tool call and the options; the answer chosen runs
/// the call.
#[test]
fn a_permission_is_asked_in_v1s_shape() {
    let (mut client, session, _) = open(&json!({}));
    let answer = prompted(&mut client, &session, "permit");
    assert_eq!(answer["result"]["stopReason"], "end_turn");
    let asked = &client.permissions[0];
    assert_eq!(asked["toolCall"]["toolCallId"], "call-1");
    assert_eq!(asked["options"].as_array().map(Vec::len), Some(3));
    assert!(asked.get("title").is_none() && asked.get("subject").is_none());
    assert!(client.text(&session, "agent").ends_with("chose allow"));
}

/// v1 prompt turn, "Cancellation": `session/cancel` ends the prompt `cancelled`; a failed turn
/// is the prompt's error answer.
#[test]
fn a_cancel_ends_the_prompt_cancelled_and_a_failure_is_an_error() {
    let (mut client, session, _) = open(&json!({}));
    let id = client.prompt(&session, "slow 1000 10");
    client.until(|client| client.kinds(&session).len() >= 2);
    client.notify("session/cancel", &json!({ "sessionId": session }));
    let answer = client.answer(id);
    assert_eq!(answer["result"], json!({ "stopReason": "cancelled" }));
    let failed = prompted(&mut client, &session, "fail");
    assert_eq!(failed["error"]["code"], -32603);
}

/// v1 session setup, "Loading sessions": the history as chunks before the answer; a resume
/// replays nothing; both answer the modes and options.
#[test]
fn load_replays_the_history_before_its_answer_and_resume_does_not() {
    let (mut client, session, _) = open(&json!({}));
    prompted(&mut client, &session, "say hi");
    let before = client.kinds(&session).len();
    let params = json!({ "sessionId": session, "cwd": "/tmp", "mcpServers": [] });
    let loaded = client.result("session/load", params.clone());
    let replayed: Vec<String> = client.kinds(&session).split_off(before);
    assert_eq!(replayed, ["user_message_chunk", "agent_message_chunk"]);
    assert_eq!(loaded["modes"]["currentModeId"], "ask");
    let resumed = client.result("session/resume", params);
    assert_eq!(client.kinds(&session).len(), before + 2);
    assert_eq!(ids(&resumed["configOptions"], "id"), ["model", "mode"]);
}

/// v1 session modes and session config options: `set_mode`, a select set by its bare value and
/// a boolean by `type: "boolean"`, answered with every option; the list and a close.
#[test]
fn modes_and_options_are_set_in_v1s_forms_and_the_session_listed() {
    let booleans = json!({ "session": { "configOptions": { "boolean": {} } } });
    let (mut client, session, _) = open(&booleans);
    let set = json!({ "sessionId": session, "modeId": "code" });
    assert_eq!(client.result("session/set_mode", set), json!({}));
    let model = json!({ "sessionId": session, "configId": "model", "value": "smart" });
    let options = client.result("session/set_config_option", model)["configOptions"].clone();
    assert_eq!(options[0]["currentValue"], "smart");
    assert_eq!(options[1]["currentValue"], "code");
    let think =
        json!({ "sessionId": session, "configId": "think", "type": "boolean", "value": true });
    let options = client.result("session/set_config_option", think)["configOptions"].clone();
    assert_eq!(options[2]["currentValue"], true);
    let listed = client.result("session/list", json!({}));
    assert_eq!(listed["sessions"][0]["sessionId"], session.as_str());
    let closed = client.result("session/close", json!({ "sessionId": session }));
    assert_eq!(closed, json!({}));
}
