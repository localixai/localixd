//! Questions an agent puts to a client, both ways: permissions and elicitations.

use super::rig::{self, ask, req, request};
use localixd_contracts::frame::{Inbound, ToClient, ToHarness};
use serde_json::{Value, json};

fn options() -> Value {
    json!([
        { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
        { "optionId": "x", "name": "X", "kind": "_maybe" },
    ])
}

fn put(
    client: &mut crate::ClientV1,
    method: &'static str,
    params: Value,
) -> crate::Step<ToClient, Inbound> {
    let step = client.to_client(ToClient::Ask {
        ask: ask(3),
        method,
        params,
    });
    rig::checked_to_client(&step, Some(method));
    step
}

#[test]
fn a_v2_permission_is_put_to_v1_with_a_tool_call() {
    let mut client = rig::client(json!({}));
    let subject = json!({ "type": "tool_call", "toolCall": { "toolCallId": "t1", "title": "Run", "status": "paused" } });
    let step = put(
        &mut client,
        "session/request_permission",
        json!({ "sessionId": "s1", "title": "Run it?", "subject": subject, "options": options() }),
    );
    let [ToClient::Ask { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}")
    };
    assert_eq!(
        params["toolCall"],
        json!({ "toolCallId": "t1", "title": "Run", "status": "pending" })
    );
    assert_eq!(params["options"].as_array().map(Vec::len), Some(1));
    let command = json!({ "type": "command", "command": "cargo test", "cwd": "/w" });
    let step = put(
        &mut client,
        "session/request_permission",
        json!({ "sessionId": "s1", "title": "Run?", "subject": command, "options": options() }),
    );
    let [ToClient::Ask { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}")
    };
    assert_eq!(params["toolCall"]["title"], "Run?: cargo test");
    assert!(
        params["toolCall"]["toolCallId"]
            .as_str()
            .is_some_and(|id| id.starts_with(crate::ids::PREFIX))
    );
    let answer = json!({ "outcome": { "outcome": "selected", "optionId": "allow" } });
    let step = client.from_client(Inbound::Answer {
        ask: ask(3),
        result: Ok(answer.clone()),
    });
    rig::checked_from_client(&step, Some("session/request_permission"));
    assert_eq!(
        step.on,
        vec![Inbound::Answer {
            ask: ask(3),
            result: Ok(answer)
        }]
    );
}

#[test]
fn a_permission_with_no_option_v1_has_is_cancelled_for_the_core() {
    let mut client = rig::client(json!({}));
    let only = json!([{ "optionId": "x", "name": "X", "kind": "_maybe" }]);
    let step = put(
        &mut client,
        "session/request_permission",
        json!({ "sessionId": "s1", "title": "?", "options": only }),
    );
    assert_eq!(step.on, []);
    assert_eq!(
        step.back,
        vec![Inbound::Answer {
            ask: ask(3),
            result: Ok(json!({ "outcome": { "outcome": "cancelled" } }))
        }]
    );
    let withdrawn = client.to_client(ToClient::Withdraw(ask(3)));
    assert!(withdrawn.on.is_empty(), "the client never saw it");
}

#[test]
fn an_elicitation_goes_only_to_a_client_that_advertised_it() {
    let form = json!({ "sessionId": "s1", "mode": "form", "message": "Name?",
        "requestedSchema": { "type": "object", "properties": { "n": { "type": "string" } } } });
    let mut plain = rig::client(json!({}));
    let step = put(&mut plain, "elicitation/create", form.clone());
    assert!(
        matches!(step.back.as_slice(), [Inbound::Answer { result: Err(error), .. }] if i32::from(error.code) == -32601)
    );
    let mut able = rig::client(json!({ "elicitation": { "form": {} } }));
    let step = put(&mut able, "elicitation/create", form);
    assert_eq!(step.on.len(), 1);
    let withdrawn = able.to_client(ToClient::Withdraw(ask(3)));
    assert_eq!(withdrawn.on, vec![ToClient::Withdraw(ask(3))]);
}

#[test]
fn a_v1_permission_is_put_to_the_core_with_a_title_and_subject() {
    let mut harness = rig::harness(json!({}));
    let call = json!({ "toolCallId": "t1", "title": "Write /a", "kind": "edit", "status": null });
    let step = harness.from_harness(request(
        4,
        "session/request_permission",
        json!({ "sessionId": "s1", "toolCall": call, "options": [options()[0].clone()] }),
    ));
    rig::checked_from_harness(&step, None);
    let [Inbound::Request { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}")
    };
    assert_eq!(params["title"], "Write /a");
    assert_eq!(
        params["subject"],
        json!({ "type": "tool_call", "toolCall": { "toolCallId": "t1", "title": "Write /a", "kind": "edit" } })
    );
    let odd = json!({ "outcome": { "outcome": "_later" } });
    let step = harness.to_harness(ToHarness::Answer {
        req: req(4),
        result: Ok(odd),
    });
    rig::checked_to_harness(&step, Some("session/request_permission"));
    assert_eq!(
        step.on,
        vec![ToHarness::Answer {
            req: req(4),
            result: Ok(json!({ "outcome": { "outcome": "cancelled" } }))
        }]
    );
    let empty = json!({ "sessionId": "s1", "toolCall": { "toolCallId": "t2" }, "options": [] });
    let step = harness.from_harness(request(5, "session/request_permission", empty));
    rig::checked_from_harness(&step, Some("session/request_permission"));
    assert!(step.on.is_empty() && step.back.len() == 1, "{step:?}");
}

#[test]
fn a_v1_elicitation_loses_its_pattern_and_its_answer_what_v1_cannot_hold() {
    let mut harness = rig::harness(json!({}));
    let form = json!({ "sessionId": "s1", "mode": "form", "message": "Code?",
        "requestedSchema": { "type": "object", "properties": { "c": { "type": "string", "pattern": "^[0-9]+$" } } } });
    let step = harness.from_harness(request(6, "elicitation/create", form));
    rig::checked_from_harness(&step, None);
    let [Inbound::Request { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}")
    };
    assert!(
        params["requestedSchema"]["properties"]["c"]
            .get("pattern")
            .is_none()
    );
    assert_eq!(step.lost.len(), 1);
    let answer = json!({ "action": "accept", "content": { "c": "12", "o": { "deep": true } } });
    let step = harness.to_harness(ToHarness::Answer {
        req: req(6),
        result: Ok(answer),
    });
    rig::checked_to_harness(&step, Some("elicitation/create"));
    assert_eq!(
        step.on,
        vec![ToHarness::Answer {
            req: req(6),
            result: Ok(json!({ "action": "accept", "content": { "c": "12" } }))
        }]
    );
}
