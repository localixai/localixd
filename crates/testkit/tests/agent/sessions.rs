//! Questions and sessions: permissions, forms, links, resuming with replay, listing, options,
//! signing in (`fake-agent-sessions.test.ts`).

use crate::client::Client;
use serde_json::{Value, json};
use std::time::Duration;

fn open_with(env: &[(&str, &str)], set: impl FnOnce(&mut Client)) -> (Client, String, Value) {
    let mut client = Client::start(env);
    set(&mut client);
    client.initialize();
    let made = client.new_session("/tmp");
    let session = made["sessionId"].as_str().unwrap().to_owned();
    (client, session, made["configOptions"].clone())
}

fn open() -> (Client, String, Value) {
    open_with(&[], |_| {})
}

#[test]
fn a_permission_asks_in_the_v2_shape_and_the_turn_goes_on_with_the_answer() {
    let (mut client, session, _) = open();
    let (_, idle) = client.turn(&session, "permit");
    assert_eq!(idle["stopReason"], "end_turn");
    let asked = &client.permissions[0];
    assert_eq!(asked["title"], "Run ls");
    assert_eq!(asked["subject"]["type"], "tool_call");
    let options: Vec<&Value> = asked["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| &one["optionId"])
        .collect();
    assert_eq!(options, [&json!("allow"), &json!("always"), &json!("deny")]);
    assert_eq!(client.text(&session, "agent"), "chose allow");
}

#[test]
fn a_rejected_permission_fails_the_tool_call() {
    let (mut client, session, _) = open_with(&[], |client| {
        client.permission =
            |_| Some(json!({ "outcome": { "outcome": "selected", "optionId": "deny" } }));
    });
    client.turn(&session, "permit");
    let statuses: Vec<Value> = client
        .of(&session)
        .filter(|update| update["toolCallId"] == "call-1")
        .map(|update| update["status"].clone())
        .collect();
    assert_eq!(statuses, [json!("pending"), json!("failed")]);
    assert_eq!(client.text(&session, "agent"), "chose deny");
}

#[test]
fn a_cancel_withdraws_an_open_permission_and_the_turn_ends_cancelled() {
    let (mut client, session, _) = open_with(&[], |client| client.permission = |_| None);
    client.prompt(&session, "permit");
    client.until(|client| client.permissions.len() == 1);
    client.notify("session/cancel", &json!({ "sessionId": session }));
    client.until(|client| client.withdrawn.len() == 1);
    assert_eq!(client.idle(&session, 1)["stopReason"], "cancelled");
}

#[test]
fn a_form_is_asked_with_elicitation_create_and_its_answer_is_said() {
    let (mut client, session, _) = open_with(&[], |client| {
        client.form = |_| Some(json!({ "action": "accept", "content": { "colour": "red" } }));
    });
    client.turn(&session, "ask");
    assert_eq!(client.forms[0]["mode"], "form");
    assert_eq!(client.text(&session, "agent"), r#"accept {"colour":"red"}"#);
}

#[test]
fn a_link_is_asked_then_completed() {
    let (mut client, session, _) = open();
    client.turn(&session, "link");
    assert_eq!(client.forms[0]["mode"], "url");
    assert_eq!(
        client.completed,
        [json!({ "elicitationId": format!("link-{session}") })]
    );
    assert_eq!(client.text(&session, "agent"), "link decline");
}

/// The resume's params, with a replay from the start or none.
fn resume(session: &str, replay: bool) -> Value {
    let mut params = json!({ "sessionId": session, "cwd": "/tmp", "mcpServers": [] });
    if replay {
        params["replayFrom"] = json!({ "type": "start" });
    }
    params
}

#[test]
fn resume_with_replay_sends_the_history_replay_complete_then_the_state() {
    let folder = tempfile::tempdir().unwrap();
    let state = folder.path().join("state.json").display().to_string();
    let env = [("FAKE_AGENT_STATE", state.as_str())];
    let (mut first, session, _) = open_with(&env, |_| {});
    first.turn(&session, "say one");
    first.turn(&session, "say two");
    let live = first
        .of(&session)
        .find(|update| update["sessionUpdate"] == "user_message")
        .unwrap()["messageId"]
        .clone();
    assert!(first.exit().success());
    let mut second = Client::start(&env);
    second.initialize();
    let resumed = second.result("session/resume", resume(&session, true));
    let ids: Vec<&Value> = resumed["configOptions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| &one["configId"])
        .collect();
    assert_eq!(ids, [&json!("model"), &json!("mode"), &json!("think")]);
    assert_eq!(
        second.kinds(&session),
        [
            "user_message",
            "agent_message",
            "user_message",
            "agent_message",
            "replay_complete",
            "state_update"
        ]
    );
    assert_eq!(second.text(&session, "agent"), "onetwo");
    let replayed = second.of(&session).next().unwrap()["messageId"].clone();
    assert_eq!(replayed, format!("{session}-1-u"));
    assert_eq!(live, replayed);
}

#[test]
fn resume_without_replay_sends_only_the_current_state() {
    let (mut client, session, _) = open();
    client.turn(&session, "say one");
    let before = client.updates.len();
    client.result("session/resume", resume(&session, false));
    let after: Vec<&Value> = client.updates[before..]
        .iter()
        .map(|note| &note["update"]["sessionUpdate"])
        .collect();
    assert_eq!(after, [&json!("state_update")]);
}

#[test]
fn a_stalled_replay_goes_on_only_when_released() {
    let (mut client, session, _) = open_with(&[("FAKE_AGENT_STALL_REPLAY", "1")], |_| {});
    client.turn(&session, "say one");
    let id = client.send("session/resume", &resume(&session, true));
    client.listen(Duration::from_millis(100));
    assert!(
        !client
            .kinds(&session)
            .contains(&"replay_complete".to_owned())
    );
    let status = std::process::Command::new("kill")
        .args(["-USR1", &client.pid().to_string()])
        .status();
    assert!(status.unwrap().success());
    client.answer(id);
    assert!(
        client
            .kinds(&session)
            .contains(&"replay_complete".to_owned())
    );
}

#[test]
fn an_unknown_session_is_32002() {
    let (mut client, _, _) = open();
    let id = client.send("session/resume", &resume("nope", true));
    assert_eq!(client.error_code(id), -32002);
}

#[test]
fn list_pages_by_two_filters_by_folder_delete_and_close_answer() {
    let (mut client, _, _) = open();
    client.new_session("/tmp");
    client.new_session("/var");
    let page = client.result("session/list", json!({}));
    assert_eq!(page["sessions"].as_array().unwrap().len(), 2);
    assert_eq!(page["nextCursor"], "2");
    let rest = client.result("session/list", json!({ "cursor": "2" }));
    assert_eq!(rest["sessions"].as_array().unwrap().len(), 1);
    let tmp = client.result("session/list", json!({ "cwd": "/tmp" }));
    let cwds: Vec<&Value> = tmp["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| &one["cwd"])
        .collect();
    assert_eq!(cwds, [&json!("/tmp"), &json!("/tmp")]);
    let gone = tmp["sessions"][0]["sessionId"].clone();
    client.result("session/close", json!({ "sessionId": gone }));
    client.result("session/delete", json!({ "sessionId": gone }));
    let after = client.result("session/list", json!({ "cwd": "/tmp" }));
    assert_eq!(after["sessions"].as_array().unwrap().len(), 1);
}

#[test]
fn options_are_a_model_and_a_mode_select_and_a_boolean_set_by_id_or_boolean() {
    let (mut client, session, options) = open();
    let shapes: Vec<(Value, Value)> = options
        .as_array()
        .unwrap()
        .iter()
        .map(|one| (one["configId"].clone(), one["type"].clone()))
        .collect();
    let want = [
        ("model", "select"),
        ("mode", "select"),
        ("think", "boolean"),
    ];
    assert_eq!(shapes, want.map(|(id, kind)| (json!(id), json!(kind))));
    let mut set = |request: Value| {
        let mut params = request;
        params["sessionId"] = json!(session);
        client.request("session/set_config_option", params)
    };
    let model = set(json!({ "configId": "model", "type": "id", "value": "smart" }));
    assert_eq!(model["result"]["configOptions"][0]["currentValue"], "smart");
    let think = set(json!({ "configId": "think", "type": "boolean", "value": true }));
    assert_eq!(think["result"]["configOptions"][2]["currentValue"], true);
    for wrong in [
        json!({ "configId": "mode", "type": "id", "value": "nope" }),
        json!({ "configId": "think", "type": "id", "value": "x" }),
        json!({ "configId": "other", "type": "id", "value": "x" }),
    ] {
        assert_eq!(set(wrong)["error"]["code"], -32602);
    }
}

#[test]
fn an_agent_that_needs_a_sign_in_refuses_sessions_until_auth_login() {
    let mut client = Client::start(&[("FAKE_AGENT_AUTH", "1")]);
    let init = client.initialize();
    assert_eq!(
        init["authMethods"],
        json!([
            { "type": "agent", "methodId": "login", "name": "Log in" },
            { "type": "agent", "methodId": "link", "name": "Log in with a link" },
        ])
    );
    let new = json!({ "cwd": "/tmp", "mcpServers": [] });
    let refused = client.send("session/new", &new);
    assert_eq!(client.error_code(refused), -32000);
    client.result("auth/login", json!({ "methodId": "login" }));
    client.result("session/new", new.clone());
    client.result("auth/logout", json!({}));
    let refused = client.send("session/new", &new);
    assert_eq!(client.error_code(refused), -32000);
}

#[test]
fn a_hung_session_new_ends_only_when_cancelled() {
    let mut client = Client::start(&[("FAKE_AGENT_HANG_NEW", "1")]);
    client.initialize();
    let id = client.send("session/new", &json!({ "cwd": "/tmp", "mcpServers": [] }));
    client.listen(Duration::from_millis(50));
    client.notify("$/cancel_request", &json!({ "requestId": id }));
    assert_eq!(client.error_code(id), -32800);
}

/// The bench's harness (`fake-harness.ts`): sessions made up front, titled, the first `held`
/// replaying one history of 2,000-byte messages under their own ids.
#[test]
fn the_bench_harness_has_its_sessions_and_histories_made_up_front() {
    let mut client = Client::start_with(&["bench", "/work", "3", "1", "4000"], &[]);
    let init = client.initialize();
    assert_eq!(init["info"]["name"], "bench");
    let page = client.result("session/list", json!({}));
    let titles: Vec<&Value> = page["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| &one["title"])
        .collect();
    assert_eq!(titles, [&json!("bench 2"), &json!("bench 1")]);
    client.result("session/resume", resume("bench-1", true));
    let replayed: Vec<String> = client
        .of("bench-1")
        .map(|update| update["sessionUpdate"].to_string())
        .collect();
    assert_eq!(
        replayed,
        [
            "\"user_message\"",
            "\"agent_message\"",
            "\"replay_complete\"",
            "\"state_update\""
        ]
    );
    let first = client.of("bench-1").next().unwrap().clone();
    assert_eq!(first["messageId"], "bench-1-h0");
    assert_eq!(first["content"][0]["text"].as_str().unwrap().len(), 2000);
    client.result("session/resume", resume("bench-2", true));
    assert_eq!(client.kinds("bench-2"), ["replay_complete", "state_update"]);
}
