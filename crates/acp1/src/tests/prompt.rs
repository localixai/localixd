//! The prompt lifecycle both ways (ACP v2 migration, "The new prompt lifecycle").

use super::rig::{self, ask, code, note, req, request, update};
use localixd_contracts::acp::Error;
use localixd_contracts::frame::{Inbound, ToClient, ToHarness};
use serde_json::{Value, json};

fn prompt_params() -> Value {
    json!({ "sessionId": "s1", "prompt": [{ "type": "text", "text": "hi" }] })
}

fn idle(stop: Value) -> ToClient {
    let mut state = json!({ "sessionUpdate": "state_update", "state": "idle" });
    if let Value::Object(fields) = stop {
        state.as_object_mut().unwrap().extend(fields);
    }
    ToClient::Notify {
        method: "session/update",
        params: update("s1", state),
    }
}

#[test]
fn a_v1_prompt_is_answered_at_idle_with_its_stop_reason() {
    let mut client = rig::client(json!({}));
    let step = client.from_client(request(5, "session/prompt", prompt_params()));
    rig::checked_from_client(&step, Some("session/prompt"));
    assert!(
        matches!(step.on.as_slice(), [Inbound::Request { method, .. }] if method == "session/prompt")
    );
    let inserted = client.to_client(ToClient::Answer {
        req: req(5),
        result: Ok(json!({ "messageId": "m" })),
    });
    assert!(
        inserted.on.is_empty(),
        "the insertion is held back: {inserted:?}"
    );
    let running = json!({ "sessionUpdate": "state_update", "state": "running" });
    let step = client.to_client(ToClient::Notify {
        method: "session/update",
        params: update("s1", running),
    });
    assert!(step.on.is_empty(), "a state is not said to v1: {step:?}");
    let step = client.to_client(idle(json!({ "stopReason": "end_turn" })));
    rig::checked_to_client(&step, Some("session/prompt"));
    assert_eq!(
        rig::answer_of(&step.on),
        Some(&Ok(json!({ "stopReason": "end_turn" })))
    );
    let again = client.to_client(idle(json!({ "stopReason": "end_turn" })));
    assert!(again.on.is_empty(), "answered once: {again:?}");
}

#[test]
fn a_refused_prompt_is_answered_at_once_and_a_failed_turn_with_its_error() {
    let mut client = rig::client(json!({}));
    let _ = client.from_client(request(5, "session/prompt", prompt_params()));
    let refused = client.to_client(ToClient::Answer {
        req: req(5),
        result: Err(Error::invalid_params()),
    });
    assert_eq!(code(rig::answer_of(&refused.on)), Some(-32602));
    let _ = client.from_client(request(6, "session/prompt", prompt_params()));
    let _ = client.to_client(ToClient::Answer {
        req: req(6),
        result: Ok(json!({ "messageId": "m" })),
    });
    let error = json!({ "code": -32603, "message": "Internal error" });
    let step = client.to_client(idle(json!({ "stopReason": "error", "error": error })));
    rig::checked_to_client(&step, Some("session/prompt"));
    assert_eq!(code(rig::answer_of(&step.on)), Some(-32603));
}

#[test]
fn an_idle_without_a_reason_v1_has_ends_the_turn_and_cancelled_stays() {
    for (stop, said) in [
        (json!({}), "end_turn"),
        (json!({ "stopReason": "_paused" }), "end_turn"),
        (json!({ "stopReason": "cancelled" }), "cancelled"),
    ] {
        let mut client = rig::client(json!({}));
        let _ = client.from_client(request(5, "session/prompt", prompt_params()));
        let _ = client.to_client(ToClient::Answer {
            req: req(5),
            result: Ok(json!({ "messageId": "m" })),
        });
        let step = client.to_client(idle(stop));
        rig::checked_to_client(&step, Some("session/prompt"));
        assert_eq!(
            rig::answer_of(&step.on),
            Some(&Ok(json!({ "stopReason": said })))
        );
    }
}

#[test]
fn an_idle_of_another_session_answers_nothing() {
    let mut client = rig::client(json!({}));
    let _ = client.from_client(request(5, "session/prompt", prompt_params()));
    let _ = client.to_client(ToClient::Answer {
        req: req(5),
        result: Ok(json!({ "messageId": "m" })),
    });
    let other =
        json!({ "sessionUpdate": "state_update", "state": "idle", "stopReason": "end_turn" });
    let step = client.to_client(ToClient::Notify {
        method: "session/update",
        params: update("s2", other),
    });
    assert!(step.on.is_empty(), "{step:?}");
}

#[test]
fn an_empty_v1_prompt_cannot_be_said_in_v2() {
    let mut client = rig::client(json!({}));
    let step = client.from_client(request(
        5,
        "session/prompt",
        json!({ "sessionId": "s1", "prompt": [] }),
    ));
    rig::checked_from_client(&step, Some("session/prompt"));
    assert_eq!(code(rig::answer_of(&step.back)), Some(-32602));
}

#[test]
fn a_v1_harness_prompt_is_inserted_at_once_and_its_answer_is_the_idle() {
    let mut harness = rig::harness(json!({}));
    let mut params = prompt_params();
    params["idempotencyKey"] = json!("k1");
    let step = harness.to_harness(ToHarness::Request {
        ask: ask(9),
        method: "session/prompt",
        params,
    });
    rig::checked_to_harness(&step, Some("session/prompt"));
    let [ToHarness::Request { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}");
    };
    assert!(params.get("idempotencyKey").is_none());
    assert_eq!(step.lost.len(), 1, "the key is a loss");
    let said = rig::updates_to_core(&step.back);
    assert_eq!(said[0]["sessionUpdate"], "user_message");
    assert_eq!(
        said[0]["content"],
        json!([{ "type": "text", "text": "hi" }])
    );
    assert_eq!(
        said[1],
        json!({ "sessionUpdate": "state_update", "state": "running" })
    );
    let Inbound::Answer {
        ask: answered,
        result: Ok(answer),
    } = &step.back[1]
    else {
        panic!("the answer is second: {step:?}");
    };
    assert_eq!(*answered, ask(9));
    assert_eq!(answer["messageId"], said[0]["messageId"]);
    let step = harness.from_harness(Inbound::Answer {
        ask: ask(9),
        result: Ok(json!({ "stopReason": "max_tokens" })),
    });
    rig::checked_from_harness(&step, Some("session/prompt"));
    assert_eq!(
        rig::updates_to_core(&step.on),
        vec![
            json!({ "sessionUpdate": "state_update", "state": "idle", "stopReason": "max_tokens" })
        ]
    );
    assert!(
        !step
            .on
            .iter()
            .any(|frame| matches!(frame, Inbound::Answer { .. })),
        "no second answer"
    );
}

#[test]
fn a_v1_harness_error_is_an_idle_error() {
    let mut harness = rig::harness(json!({}));
    let _ = harness.to_harness(ToHarness::Request {
        ask: ask(9),
        method: "session/prompt",
        params: prompt_params(),
    });
    let step = harness.from_harness(Inbound::Answer {
        ask: ask(9),
        result: Err(Error::internal_error()),
    });
    rig::checked_from_harness(&step, Some("session/prompt"));
    let said = rig::updates_to_core(&step.on);
    assert_eq!(said[0]["stopReason"], "error");
    assert_eq!(said[0]["error"]["code"], -32603);
}

#[test]
fn cancel_passes_both_ways() {
    let mut client = rig::client(json!({}));
    let step = client.from_client(note("session/cancel", json!({ "sessionId": "s1" })));
    rig::checked_from_client(&step, None);
    assert_eq!(step.on.len(), 1);
    let mut harness = rig::harness(json!({}));
    let cancel = ToHarness::Notify {
        method: "session/cancel",
        params: json!({ "sessionId": "s1" }),
    };
    let step = harness.to_harness(cancel);
    rig::checked_to_harness(&step, None);
    assert_eq!(step.on.len(), 1);
}
