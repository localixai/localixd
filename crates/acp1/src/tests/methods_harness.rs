//! Methods to a v1 harness (ACP v2 migration, "Method changes"): renames, setup, modes, what
//! the harness does not have answered for it.

use super::rig::{self, ask, request};
use localixd_contracts::frame::{Inbound, ToHarness};
use serde_json::{Value, json};

fn to_harness(
    harness: &mut crate::HarnessV1,
    n: u64,
    method: &'static str,
    params: Value,
) -> crate::Step<ToHarness, Inbound> {
    let step = harness.to_harness(ToHarness::Request {
        ask: ask(n),
        method,
        params,
    });
    rig::checked_to_harness(&step, Some(method));
    step
}

fn answered(step: &crate::Step<ToHarness, Inbound>) -> Option<i32> {
    step.back.iter().find_map(|frame| match frame {
        Inbound::Answer {
            result: Err(error), ..
        } => Some(error.code.into()),
        Inbound::Answer { .. }
        | Inbound::Request { .. }
        | Inbound::Notification { .. }
        | Inbound::Closed => None,
    })
}

#[test]
fn what_a_v1_harness_did_not_advertise_is_answered_for_it() {
    let mut harness = rig::harness(json!({}));
    let session = json!({ "sessionId": "s1" });
    for method in [
        "session/list",
        "session/delete",
        "auth/logout",
        "tool_call/cancel",
        "terminal/cancel",
        "session/options",
    ] {
        assert_eq!(
            answered(&to_harness(&mut harness, 1, method, session.clone())),
            Some(-32601),
            "{method}"
        );
    }
    let resume = json!({ "sessionId": "s1", "cwd": "/w", "replayFrom": { "type": "start" } });
    assert_eq!(
        answered(&to_harness(&mut harness, 2, "session/resume", resume)),
        Some(-32602),
        "no loadSession"
    );
    let step = to_harness(&mut harness, 3, "session/close", session);
    assert!(
        matches!(
            step.on.as_slice(),
            [ToHarness::Notify {
                method: "session/cancel",
                ..
            }]
        ),
        "{step:?}"
    );
    assert!(
        matches!(
            step.back.as_slice(),
            [Inbound::Answer { result: Ok(_), .. }]
        ),
        "{step:?}"
    );
    let step = harness.from_harness(request(
        4,
        "fs/read_text_file",
        json!({ "sessionId": "s1", "path": "/a" }),
    ));
    rig::checked_from_harness(&step, Some("fs/read_text_file"));
    assert!(
        matches!(
            step.back.as_slice(),
            [ToHarness::Answer { result: Err(_), .. }]
        ),
        "{step:?}"
    );
}

#[test]
fn a_v1_harness_resumes_by_load_with_the_marker_and_a_snapshot() {
    let mut harness = rig::harness(json!({ "loadSession": true }));
    let resume = json!({ "sessionId": "s1", "cwd": "/w", "replayFrom": { "type": "start" }, "mcpServers": [{ "type": "stdio", "name": "fs", "command": "/bin/fs" }] });
    let step = to_harness(&mut harness, 1, "session/resume", resume);
    let [ToHarness::Request { method, params, .. }] = step.on.as_slice() else {
        panic!("{step:?}")
    };
    assert_eq!(*method, "session/load");
    assert_eq!(
        params["mcpServers"],
        json!([{ "name": "fs", "command": "/bin/fs", "args": [], "env": [] }])
    );
    let modes = json!({ "modes": { "currentModeId": "ask", "availableModes": [{ "id": "ask", "name": "Ask" }, { "id": "code", "name": "Code" }] } });
    let step = harness.from_harness(Inbound::Answer {
        ask: ask(1),
        result: Ok(modes),
    });
    rig::checked_from_harness(&step, Some("session/resume"));
    let said = rig::updates_to_core(&step.on);
    assert_eq!(
        said,
        vec![
            json!({ "sessionUpdate": "replay_complete" }),
            json!({ "sessionUpdate": "state_update", "state": "idle" })
        ]
    );
    let Some(Inbound::Answer {
        result: Ok(answer), ..
    }) = step.on.last()
    else {
        panic!("{step:?}")
    };
    assert_eq!(
        answer["configOptions"][0]["configId"],
        crate::config::MODE_ID
    );
    let set = json!({ "sessionId": "s1", "configId": crate::config::MODE_ID, "type": "id", "value": "code" });
    let step = to_harness(&mut harness, 2, "session/set_config_option", set);
    assert!(
        matches!(
            step.on.as_slice(),
            [ToHarness::Request {
                method: "session/set_mode",
                ..
            }]
        ),
        "{step:?}"
    );
    let step = harness.from_harness(Inbound::Answer {
        ask: ask(2),
        result: Ok(json!({})),
    });
    rig::checked_from_harness(&step, Some("session/set_config_option"));
    let Some(Inbound::Answer {
        result: Ok(answer), ..
    }) = step.on.last()
    else {
        panic!("{step:?}")
    };
    assert_eq!(answer["configOptions"][0]["currentValue"], "code");
}

#[test]
fn a_v1_harness_session_new_drops_initial_options_and_keeps_commands() {
    let mut harness = rig::harness(json!({}));
    let step = to_harness(
        &mut harness,
        1,
        "session/new",
        json!({ "cwd": "/w", "configOptions": [{ "configId": "m", "value": "x" }] }),
    );
    let [ToHarness::Request { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}")
    };
    assert_eq!(params, &json!({ "cwd": "/w", "mcpServers": [] }));
    let commands = rig::update(
        "s1",
        json!({ "sessionUpdate": "available_commands_update", "availableCommands": [{ "name": "a", "description": "A" }] }),
    );
    let _ = harness.from_harness(rig::note("session/update", commands));
    let step = harness.from_harness(Inbound::Answer { ask: ask(1), result: Ok(json!({ "sessionId": "s1", "configOptions": [{ "id": "m", "name": "M", "type": "select", "currentValue": "x", "options": [{ "value": "x", "name": "X" }] }] })) });
    rig::checked_from_harness(&step, Some("session/new"));
    let Some(Inbound::Answer {
        result: Ok(answer), ..
    }) = step.on.last()
    else {
        panic!("{step:?}")
    };
    assert_eq!(answer["configOptions"][0]["configId"], "m");
    assert_eq!(
        answer["availableCommands"],
        json!([{ "type": "command", "name": "a", "description": "A" }])
    );
}
