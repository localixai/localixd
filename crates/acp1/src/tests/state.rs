//! What runs in a session for a v1 client: v1 has no `state_update`, so a client that advertised
//! `ai.localix/state` under `clientCapabilities._meta` gets each one, of its session and of a
//! subagent's session passed to it, as `_ai.localix/session/state` (D3). The prompt it ends is
//! answered as before.

use super::rig::{self, update};
use localixd_contracts::frame::ToClient;
use serde_json::{Value, json};

/// What one v2 update of `session` becomes for `client`, each frame held to its schema.
fn sent(client: &mut crate::ClientV1, session: &str, change: Value) -> (Vec<ToClient>, usize) {
    let step = client.to_client(ToClient::Notify {
        method: "session/update",
        params: update(session, change),
    });
    rig::checked_to_client(&step, None);
    (step.on, step.lost.len())
}

fn state(session: &str, params: Value) -> ToClient {
    let mut params = params;
    params["sessionId"] = session.into();
    ToClient::Notify {
        method: "_ai.localix/session/state",
        params,
    }
}

/// A turn that ended with a command, a monitor and a subagent still running.
fn idle_with_work() -> Value {
    json!({ "sessionUpdate": "state_update", "state": "idle", "stopReason": "end_turn",
        "background": [
            { "type": "terminal", "terminalId": "toolu_1" },
            { "type": "tool_call", "toolCallId": "toolu_2" },
            { "type": "subagent", "sessionId": "sub" },
            { "type": "_cron", "_meta": { "trace": "kept" } },
        ] })
}

#[test]
fn a_client_that_takes_state_gets_each_snapshot_as_ours() {
    let mut client = rig::client(json!({ "_meta": { "ai.localix/state": {} } }));
    let (on, lost) = sent(
        &mut client,
        "s1",
        json!({ "sessionUpdate": "state_update", "state": "running", "background": [] }),
    );
    assert_eq!(
        on,
        vec![state("s1", json!({ "state": "running", "background": [] }))]
    );
    assert_eq!(lost, 0);
    let (on, lost) = sent(&mut client, "s1", idle_with_work());
    let mut said = idle_with_work();
    let said = json!({ "state": "idle", "stopReason": "end_turn",
        "background": said["background"].take() });
    assert_eq!(on, vec![state("s1", said)]);
    assert_eq!(lost, 0);
    // A harness that does not report its background work: nothing is said of it.
    let (on, _) = sent(
        &mut client,
        "s1",
        json!({ "sessionUpdate": "state_update", "state": "requires_action" }),
    );
    assert_eq!(on, vec![state("s1", json!({ "state": "requires_action" }))]);
}

#[test]
fn the_session_update_s_own_meta_goes_with_it() {
    let mut client = rig::client(json!({ "_meta": { "ai.localix/state": {} } }));
    let mut params = update(
        "s1",
        json!({ "sessionUpdate": "state_update", "state": "running" }),
    );
    params["_meta"] = json!({ "ai.localix/cursor": "e1:4" });
    let step = client.to_client(ToClient::Notify {
        method: "session/update",
        params,
    });
    assert_eq!(
        step.on,
        vec![state(
            "s1",
            json!({ "state": "running", "_meta": { "ai.localix/cursor": "e1:4" } })
        )]
    );
}

#[test]
fn an_idle_snapshot_still_answers_the_prompt_it_ends() {
    let mut client = rig::client(json!({ "_meta": { "ai.localix/state": {} } }));
    let prompt = rig::request(
        7,
        "session/prompt",
        json!({ "sessionId": "s1", "prompt": [{ "type": "text", "text": "hi" }] }),
    );
    let _ = client.from_client(prompt);
    let _ = client.to_client(ToClient::Answer {
        req: rig::req(7),
        result: Ok(json!({ "messageId": "m" })),
    });
    let step = client.to_client(ToClient::Notify {
        method: "session/update",
        params: update("s1", idle_with_work()),
    });
    rig::checked_to_client(&step, Some("session/prompt"));
    let on = step.on;
    assert_eq!(
        rig::answer_of(&on),
        Some(&Ok(json!({ "stopReason": "end_turn" })))
    );
    assert!(on.iter().any(|frame| matches!(
        frame,
        ToClient::Notify {
            method: "_ai.localix/session/state",
            ..
        }
    )));
}

#[test]
fn a_client_without_the_marker_hears_nothing_of_the_state() {
    for caps in [
        json!({}),
        json!({ "_meta": { "ai.localix/terminals": {} } }),
        json!({ "_meta": { "ai.localix/state": false } }),
    ] {
        let mut client = rig::client(caps.clone());
        assert_eq!(
            sent(&mut client, "s1", idle_with_work()),
            (Vec::new(), 0),
            "{caps}"
        );
        let running = json!({ "sessionUpdate": "state_update", "state": "running" });
        assert_eq!(sent(&mut client, "s1", running), (Vec::new(), 0), "{caps}");
    }
}

#[test]
fn a_subagent_s_own_state_goes_under_its_own_id() {
    let started = json!({ "sessionUpdate": "subagent_update", "sessionId": "sub",
        "title": "Watch the build", "state": { "state": "running", "background": [] } });
    let own = json!({ "sessionUpdate": "state_update", "state": "idle",
        "background": [{ "type": "terminal", "terminalId": "toolu_9" }] });
    let mut client = rig::client(json!({ "subagents": {}, "_meta": { "ai.localix/state": {} } }));
    let _ = sent(&mut client, "s1", started.clone());
    let (on, lost) = sent(&mut client, "sub", own.clone());
    assert_eq!(
        on,
        vec![state(
            "sub",
            json!({ "state": "idle", "background": [{ "type": "terminal", "terminalId": "toolu_9" }] })
        )]
    );
    assert_eq!(lost, 0);
    // Without `subagents` a subagent's session is not said, ours included.
    let mut plain = rig::client(json!({ "_meta": { "ai.localix/state": {} } }));
    let _ = sent(&mut plain, "s1", started);
    assert_eq!(sent(&mut plain, "sub", own), (Vec::new(), 1));
}
