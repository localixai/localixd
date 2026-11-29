//! A turn: what it sends and in what order, cancelling, held prompts (`fake-agent.test.ts`).

use crate::client::Client;
use serde_json::{Value, json};

/// An initialized agent and a session in `/tmp`.
fn open(env: &[(&str, &str)]) -> (Client, String, Value) {
    let mut client = Client::start(env);
    let init = client.initialize();
    let session = client.new_session("/tmp")["sessionId"]
        .as_str()
        .unwrap()
        .to_owned();
    (client, session, init)
}

#[test]
fn initialize_advertises_v2_capabilities_and_no_sign_in_unless_asked() {
    let (_client, _, init) = open(&[]);
    assert_eq!(init["protocolVersion"], 2);
    assert_eq!(init["info"]["name"], "fake");
    assert_eq!(
        init["capabilities"]["session"],
        json!({ "prompt": { "image": {}, "embeddedContext": {} }, "mcp": { "stdio": {}, "http": {} }, "delete": {} })
    );
    assert_eq!(init["authMethods"], json!([]));
}

#[test]
fn a_prompt_is_answered_with_its_message_id_then_the_turn_runs_to_idle() {
    let (mut client, session, _) = open(&[]);
    let (message_id, idle) = client.turn(&session, "say hello there");
    assert_eq!(idle["stopReason"], "end_turn");
    assert_eq!(message_id, format!("{session}-1-u"));
    assert_eq!(
        client.kinds(&session),
        [
            "user_message",
            "state_update",
            "session_info_update",
            "agent_message_chunk",
            "agent_message_chunk",
            "state_update"
        ]
    );
    assert_eq!(client.text(&session, "agent"), "hello there");
    assert_eq!(client.text(&session, "user"), "say hello there");
    let mut ids: Vec<&Value> = client
        .of(&session)
        .filter(|update| update["sessionUpdate"] == "agent_message_chunk")
        .map(|update| &update["messageId"])
        .collect();
    ids.dedup();
    assert_eq!(ids.len(), 1);
}

#[test]
fn a_tool_call_is_upserted_its_output_streamed_as_a_content_chunk() {
    let (mut client, session, _) = open(&[]);
    client.turn(&session, "tool");
    let tools: Vec<(String, Value)> = client
        .of(&session)
        .filter(|update| {
            update["sessionUpdate"]
                .as_str()
                .unwrap()
                .starts_with("tool_call")
        })
        .map(|update| {
            (
                update["sessionUpdate"].as_str().unwrap().to_owned(),
                update["status"].clone(),
            )
        })
        .collect();
    let want = [
        ("tool_call_update", json!("pending")),
        ("tool_call_update", json!("in_progress")),
        ("tool_call_content_chunk", Value::Null),
        ("tool_call_update", json!("completed")),
    ];
    let want: Vec<(String, Value)> = want
        .into_iter()
        .map(|(kind, status)| (kind.to_owned(), status))
        .collect();
    assert_eq!(tools, want);
}

#[test]
fn plan_notice_usage_thought_and_an_edit_are_what_v2_sends_for_them() {
    let (mut client, session, _) = open(&[]);
    for text in ["plan", "notice careful", "usage", "think hmm", "edit"] {
        client.turn(&session, text);
    }
    let kinds = client.kinds(&session);
    for kind in [
        "plan_update",
        "notice",
        "usage_update",
        "agent_thought_chunk",
    ] {
        assert!(kinds.iter().any(|one| one == kind), "{kind}: {kinds:?}");
    }
    assert_eq!(client.text(&session, "thought"), "hmm");
    let edit = client
        .of(&session)
        .find(|update| update["toolCallId"] == "edit-1")
        .unwrap();
    assert_eq!(edit["content"][0]["type"], "diff");
}

#[test]
fn a_failing_script_ends_the_turn_idle_with_an_error_the_session_usable_after() {
    let (mut client, session, _) = open(&[]);
    let (_, failed) = client.turn(&session, "fail");
    assert_eq!(failed["stopReason"], "error");
    assert_eq!(failed["error"]["code"], -32603);
    let (_, after) = client.turn(&session, "say ok");
    assert_eq!(after["stopReason"], "end_turn");
}

/// As a process, a crash exits 3 mid-turn (the TypeScript in-process fake throws instead).
#[test]
fn a_crash_exits_the_process_3_mid_turn() {
    let (mut client, session, _) = open(&[]);
    client.prompt(&session, "crash");
    assert_eq!(client.exited().code(), Some(3));
    assert_eq!(
        client.idles(&session),
        Vec::<Value>::new(),
        "the turn never ended"
    );
}

#[test]
fn a_content_type_the_agent_did_not_advertise_is_refused_before_it_is_inserted() {
    let (mut client, session, _) = open(&[]);
    let prompt = json!([{ "type": "audio", "data": "AA==", "mimeType": "audio/wav" }]);
    let id = client.send(
        "session/prompt",
        &json!({ "sessionId": session, "prompt": prompt }),
    );
    assert_eq!(client.error_code(id), -32602);
    assert_eq!(client.kinds(&session), Vec::<String>::new());
}

#[test]
fn the_same_idempotency_key_inserts_one_message() {
    let (mut client, session, _) = open(&[]);
    let params = json!({ "sessionId": session, "prompt": [{ "type": "text", "text": "say once" }], "idempotencyKey": "k-1" });
    let first = client.send("session/prompt", &params);
    let second = client.send("session/prompt", &params);
    let (first, second) = (client.answer(first), client.answer(second));
    assert_eq!(second["result"]["messageId"], first["result"]["messageId"]);
    client.idle(&session, 1);
    let users = client
        .kinds(&session)
        .into_iter()
        .filter(|kind| kind == "user_message")
        .count();
    assert_eq!(users, 1);
}

#[test]
fn session_cancel_stops_a_slow_turn_idle_with_cancelled() {
    let (mut client, session, _) = open(&[]);
    let id = client.prompt(&session, "slow 100 10");
    client.answer(id);
    client.until(|client| !client.text(&session, "agent").is_empty());
    client.notify("session/cancel", &json!({ "sessionId": session }));
    assert_eq!(client.idle(&session, 1)["stopReason"], "cancelled");
    assert!(client.text(&session, "agent").split(' ').count() < 100);
}

#[test]
fn a_prompt_sent_during_a_turn_is_held_then_runs_after_it() {
    let (mut client, session, _) = open(&[]);
    let first = client.prompt(&session, "slow 3 10");
    let second = client.prompt(&session, "say next");
    assert_eq!(
        client.answer(first)["result"]["messageId"],
        format!("{session}-1-u")
    );
    assert_eq!(
        client.answer(second)["result"]["messageId"],
        format!("{session}-2-u")
    );
    client.until(|client| client.text(&session, "agent").ends_with("next"));
    let kinds = client.kinds(&session);
    let first_idle = kinds
        .iter()
        .enumerate()
        .filter(|(_, kind)| *kind == "state_update")
        .nth(1)
        .unwrap()
        .0;
    let last_user = kinds
        .iter()
        .rposition(|kind| kind == "user_message")
        .unwrap();
    assert!(last_user > first_idle, "{kinds:?}");
}

#[test]
fn a_cancel_refuses_the_prompts_held_behind_the_turn_with_32800() {
    let (mut client, session, _) = open(&[]);
    let running = client.prompt(&session, "slow 100 10");
    let held = client.prompt(&session, "say never");
    client.answer(running);
    client.until(|client| !client.text(&session, "agent").is_empty());
    client.notify("session/cancel", &json!({ "sessionId": session }));
    assert_eq!(client.error_code(held), -32800);
    assert_eq!(client.idle(&session, 1)["stopReason"], "cancelled");
    assert!(!client.text(&session, "agent").contains("never"));
}

#[test]
fn session_close_cancels_the_turn_and_answers_after_its_idle() {
    let (mut client, session, _) = open(&[]);
    let id = client.prompt(&session, "slow 100 10");
    client.answer(id);
    client.until(|client| !client.text(&session, "agent").is_empty());
    client.result("session/close", json!({ "sessionId": session }));
    let last = client.updates.last().unwrap()["update"].clone();
    assert_eq!(last["state"], "idle");
    assert_eq!(last["stopReason"], "cancelled");
}
