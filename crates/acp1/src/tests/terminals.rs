//! A command's output for a v1 client: v1 has no `terminal_update` or `terminal_output_chunk`, so
//! a client that advertised `ai.localix/terminals` under `clientCapabilities._meta` gets them
//! unchanged in `_ai.localix/session/terminal`, and keeps a tool call's `terminal` item (D3).

use super::rig::{self, update};
use localixd_contracts::frame::ToClient;
use serde_json::{Value, json};

/// What one v2 update of session `s1` becomes for `client`, each frame held to its schema.
fn sent(client: &mut crate::ClientV1, change: Value) -> (Vec<ToClient>, usize) {
    let step = client.to_client(ToClient::Notify {
        method: "session/update",
        params: update("s1", change),
    });
    rig::checked_to_client(&step, None);
    (step.on, step.lost.len())
}

fn started() -> Value {
    json!({ "sessionUpdate": "terminal_update", "terminalId": "toolu_1", "command": "sleep 5" })
}

fn output() -> Value {
    json!({ "sessionUpdate": "terminal_update", "terminalId": "toolu_1", "output": { "data": "aGkK" } })
}

fn exited() -> Value {
    json!({ "sessionUpdate": "terminal_update", "terminalId": "toolu_1", "exitStatus": { "exitCode": 0 } })
}

fn chunk() -> Value {
    json!({ "sessionUpdate": "terminal_output_chunk", "terminalId": "toolu_1", "data": "bW9yZQo=" })
}

fn holding_terminal() -> Value {
    json!({ "sessionUpdate": "tool_call_update", "toolCallId": "toolu_1", "title": "sleep 5",
        "content": [{ "type": "terminal", "terminalId": "toolu_1" }] })
}

#[test]
fn a_client_that_takes_terminals_gets_them_unchanged_as_ours() {
    let mut client = rig::client(json!({ "_meta": { "ai.localix/terminals": {} } }));
    for change in [started(), output(), chunk(), exited()] {
        let (on, lost) = sent(&mut client, change.clone());
        assert_eq!(
            on,
            vec![ToClient::Notify {
                method: "_ai.localix/session/terminal",
                params: json!({ "sessionId": "s1", "update": change }),
            }]
        );
        assert_eq!(lost, 0);
    }
    let (on, lost) = sent(&mut client, holding_terminal());
    assert_eq!(
        rig::updates_to_client(&on)[0]["content"],
        json!([{ "type": "terminal", "terminalId": "toolu_1" }])
    );
    assert_eq!(lost, 0);
}

#[test]
fn a_client_without_the_marker_hears_nothing_of_a_terminal() {
    for caps in [
        json!({}),
        json!({ "terminal": true }),
        json!({ "_meta": { "ai.localix/terminals": false } }),
    ] {
        let mut client = rig::client(caps.clone());
        for change in [started(), output(), chunk(), exited()] {
            assert_eq!(sent(&mut client, change), (Vec::new(), 1), "{caps}");
        }
        let (on, lost) = sent(&mut client, holding_terminal());
        assert_eq!(
            rig::updates_to_client(&on)[0]["content"],
            json!([]),
            "{caps}"
        );
        assert_eq!(lost, 1, "the terminal item, {caps}");
    }
}
