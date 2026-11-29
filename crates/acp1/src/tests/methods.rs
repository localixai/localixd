//! Methods from a v1 client (ACP v2 migration, "Method changes"): renames, setup, modes, what
//! v1 does not have.

use super::rig::{self, code, req, request};
use localixd_contracts::frame::{Inbound, ToClient};
use serde_json::{Value, json};

fn mode_options() -> Value {
    json!([{
        "configId": "mode", "name": "Mode", "category": "mode", "type": "select",
        "currentValue": "ask",
        "options": [{ "value": "ask", "name": "Ask" }, { "value": "code", "name": "Code" }],
    }, { "configId": "fast", "name": "Fast", "type": "boolean", "currentValue": false }])
}

fn method_of(frames: &[Inbound]) -> Option<&str> {
    frames.iter().find_map(|frame| match frame {
        Inbound::Request { method, .. } => Some(method.as_str()),
        Inbound::Notification { .. } | Inbound::Answer { .. } | Inbound::Closed => None,
    })
}

#[test]
fn a_v1_client_signs_in_and_out_by_the_v2_names() {
    let mut client = rig::client(json!({}));
    let step = client.from_client(request(1, "authenticate", json!({ "methodId": "x/login" })));
    rig::checked_from_client(&step, None);
    assert_eq!(method_of(&step.on), Some("auth/login"));
    let step = client.from_client(request(2, "logout", json!({})));
    assert_eq!(method_of(&step.on), Some("auth/logout"));
    let step = client.from_client(request(3, "session/fork", json!({})));
    assert_eq!(
        code(rig::answer_of(&step.back)),
        Some(-32601),
        "not a v1 method"
    );
    let step = client.from_client(request(4, "_ai.localix/x", json!({ "a": 1 })));
    assert_eq!(method_of(&step.on), Some("_ai.localix/x"), "ours pass");
}

#[test]
fn a_v1_session_new_and_its_answer() {
    let mut client = rig::client(json!({}));
    let params = json!({
        "cwd": "/w", "mcpServers": [
            { "name": "fs", "command": "/bin/fs", "args": [], "env": [] },
            { "type": "sse", "name": "old", "url": "https://x", "headers": [] },
        ],
    });
    let step = client.from_client(request(1, "session/new", params));
    rig::checked_from_client(&step, Some("session/new"));
    let [Inbound::Request { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}")
    };
    assert_eq!(
        params["mcpServers"],
        json!([{ "type": "stdio", "name": "fs", "command": "/bin/fs", "args": [], "env": [] }])
    );
    let answer = json!({
        "sessionId": "s1", "configOptions": mode_options(),
        "availableCommands": [{ "type": "command", "name": "plan", "description": "Plan", "input": { "type": "text", "hint": "what" } }],
    });
    let step = client.to_client(ToClient::Answer {
        req: req(1),
        result: Ok(answer),
    });
    rig::checked_to_client(&step, Some("session/new"));
    let Some(Ok(answer)) = rig::answer_of(&step.on) else {
        panic!("{step:?}")
    };
    assert_eq!(answer["sessionId"], "s1");
    assert_eq!(answer["configOptions"][0]["id"], "mode");
    assert_eq!(
        answer["configOptions"].as_array().map(Vec::len),
        Some(1),
        "no boolean without the capability"
    );
    assert_eq!(answer["modes"]["currentModeId"], "ask");
    assert_eq!(
        answer["modes"]["availableModes"][1],
        json!({ "id": "code", "name": "Code" })
    );
    let said = rig::updates_to_client(&step.on);
    assert_eq!(
        said[0]["availableCommands"],
        json!([{ "name": "plan", "description": "Plan", "input": { "hint": "what" } }])
    );
}

#[test]
fn a_v1_load_is_a_resume_with_replay_and_set_mode_a_config_option() {
    let mut client = rig::client(json!({ "session": { "configOptions": { "boolean": {} } } }));
    let step = client.from_client(request(
        1,
        "session/load",
        json!({ "sessionId": "s1", "cwd": "/w", "mcpServers": [] }),
    ));
    rig::checked_from_client(&step, Some("session/resume"));
    let [Inbound::Request { method, params, .. }] = step.on.as_slice() else {
        panic!("{step:?}")
    };
    assert_eq!(
        (method.as_str(), &params["replayFrom"]),
        ("session/resume", &json!({ "type": "start" }))
    );
    let step = client.to_client(ToClient::Answer {
        req: req(1),
        result: Ok(json!({ "configOptions": mode_options() })),
    });
    rig::checked_to_client(&step, Some("session/load"));
    let Some(Ok(answer)) = rig::answer_of(&step.on) else {
        panic!("{step:?}")
    };
    assert_eq!(
        answer["configOptions"].as_array().map(Vec::len),
        Some(2),
        "booleans with the capability"
    );
    let step = client.from_client(request(
        2,
        "session/set_mode",
        json!({ "sessionId": "s1", "modeId": "code" }),
    ));
    rig::checked_from_client(&step, Some("session/set_config_option"));
    let [Inbound::Request { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}")
    };
    assert_eq!(
        params,
        &json!({ "sessionId": "s1", "configId": "mode", "type": "id", "value": "code" })
    );
    let mut options = mode_options();
    options[0]["currentValue"] = json!("code");
    let step = client.to_client(ToClient::Answer {
        req: req(2),
        result: Ok(json!({ "configOptions": options })),
    });
    rig::checked_to_client(&step, Some("session/set_mode"));
    assert_eq!(rig::answer_of(&step.on), Some(&Ok(json!({}))));
    let step = client.from_client(request(
        3,
        "session/set_mode",
        json!({ "sessionId": "s9", "modeId": "code" }),
    ));
    assert_eq!(
        code(rig::answer_of(&step.back)),
        Some(-32602),
        "a session with no mode option"
    );
}

#[test]
fn a_v1_set_config_option_gets_its_type() {
    let mut client = rig::client(json!({}));
    let step = client.from_client(request(
        1,
        "session/set_config_option",
        json!({ "sessionId": "s1", "configId": "m", "value": "a" }),
    ));
    rig::checked_from_client(&step, Some("session/set_config_option"));
    let [Inbound::Request { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}")
    };
    assert_eq!(params["type"], "id");
    let boolean = json!({ "sessionId": "s1", "configId": "f", "type": "boolean", "value": true });
    let step = client.from_client(request(2, "session/set_config_option", boolean));
    rig::checked_from_client(&step, Some("session/set_config_option"));
}
