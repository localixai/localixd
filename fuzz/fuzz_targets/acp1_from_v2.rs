//! A frame of the core's for a v1 peer, as the v1 translator reads it: the method's name, a
//! newline, and its params as JSON (sent as a notification, a request and an answer of each).
//! Whatever the bytes, `ClientV1::to_client` and `HarnessV1::to_harness` give a step and never
//! panic (P4, V5).

#![no_main]

use libfuzzer_sys::fuzz_target;
use localixd_acp1::{ClientV1, HarnessV1};
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient, ToHarness};
use serde_json::{Value, json};

/// The methods the core sends, as static names; any other is an extension.
const METHODS: [&str; 14] = [
    "initialize",
    "session/update",
    "session/request_permission",
    "elicitation/create",
    "elicitation/complete",
    "session/new",
    "session/resume",
    "session/prompt",
    "session/cancel",
    "session/set_config_option",
    "session/close",
    "session/list",
    "auth/logout",
    "_ai.localix/x",
];

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let (method, params) = text.split_once('\n').unwrap_or((text, "null"));
    let Ok(params) = serde_json::from_str::<Value>(params) else {
        return;
    };
    let method = METHODS
        .into_iter()
        .find(|known| *known == method)
        .unwrap_or("_other");
    let mut client = ClientV1::new();
    let init =
        json!({ "protocolVersion": 1, "clientCapabilities": { "plan": {}, "elicitation": {} } });
    let _ = client.from_client(Inbound::Request {
        req: ReqId::new(1),
        method: "initialize".into(),
        params: init,
    });
    for frame in [
        ToClient::Notify {
            method,
            params: params.clone(),
        },
        ToClient::Ask {
            ask: AskId::new(2),
            method,
            params: params.clone(),
        },
        ToClient::Answer {
            req: ReqId::new(1),
            result: Ok(params.clone()),
        },
        ToClient::Withdraw(AskId::new(2)),
    ] {
        let _ = client.to_client(frame);
    }
    let answer = json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": true } });
    let Ok((mut harness, _)) = HarnessV1::new(answer) else {
        return;
    };
    for frame in [
        ToHarness::Request {
            ask: AskId::new(3),
            method,
            params: params.clone(),
        },
        ToHarness::Notify {
            method,
            params: params.clone(),
        },
        ToHarness::Answer {
            req: ReqId::new(4),
            result: Ok(params),
        },
    ] {
        let _ = harness.to_harness(frame);
    }
});
