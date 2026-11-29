//! A frame a v1 peer sends, as the v1 translator reads it: the method's name, a newline, and its
//! params as JSON (a request, a notification and an answer of each are tried). Whatever the bytes,
//! `HarnessV1::from_harness` and `ClientV1::from_client` give a step and never panic (P4, V5).

#![no_main]

use libfuzzer_sys::fuzz_target;
use localixd_acp1::{ClientV1, HarnessV1};
use localixd_contracts::frame::{AskId, Inbound, ReqId};
use serde_json::{Value, json};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let (method, params) = text.split_once('\n').unwrap_or((text, "null"));
    let Ok(params) = serde_json::from_str::<Value>(params) else {
        return;
    };
    let answer = json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": true } });
    let Ok((mut harness, _)) = HarnessV1::new(answer) else {
        return;
    };
    let mut client = ClientV1::new();
    let frames = [
        Inbound::Request {
            req: ReqId::new(1),
            method: method.to_owned(),
            params: params.clone(),
        },
        Inbound::Notification {
            method: method.to_owned(),
            params: params.clone(),
        },
        Inbound::Answer {
            ask: AskId::new(1),
            result: Ok(params),
        },
        Inbound::Closed,
    ];
    for frame in frames {
        let _ = harness.from_harness(frame.clone());
        let _ = client.from_client(frame);
    }
});
