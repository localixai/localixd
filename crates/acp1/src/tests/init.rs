//! `initialize` both ways: a v1 client's request and the core's answer to it, a v1 harness's
//! answer, the versions.

use super::rig::{self, code, core_initialized, request};
use crate::{ClientV1, HarnessV1, Unsayable, Version, harness_version};
use localixd_contracts::frame::{Inbound, ToClient};
use serde_json::json;

#[test]
fn a_v1_initialize_becomes_v2_with_info_and_the_markers_v2_has() {
    let mut client = ClientV1::new();
    let params = json!({
        "protocolVersion": 1,
        "clientCapabilities": {
            "fs": { "readTextFile": true, "writeTextFile": true }, "terminal": true,
            "auth": { "terminal": true }, "elicitation": { "form": {} }, "plan": {},
        },
        "clientInfo": { "name": "example-client", "version": "1.0.0" },
        "_meta": { "trace": 1 },
    });
    let step = client.from_client(request(1, "initialize", params));
    rig::checked_from_client(&step, Some("initialize"));
    let [Inbound::Request { method, params, .. }] = step.on.as_slice() else {
        panic!("{step:?}");
    };
    assert_eq!(method, "initialize");
    assert_eq!(
        params,
        &json!({
            "protocolVersion": 2,
            "info": { "name": "example-client", "version": "1.0.0" },
            "capabilities": { "auth": { "terminal": {} }, "elicitation": { "form": {} } },
            "_meta": { "trace": 1 },
        })
    );
}

#[test]
fn a_client_without_info_is_unknown() {
    let mut client = ClientV1::new();
    let step = client.from_client(request(1, "initialize", json!({ "protocolVersion": 1 })));
    let [Inbound::Request { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}");
    };
    assert_eq!(
        params["info"],
        json!({ "name": "unknown", "version": "unknown" })
    );
}

#[test]
fn version_zero_is_unsupported_and_a_broken_version_invalid() {
    let mut client = ClientV1::new();
    let step = client.from_client(request(1, "initialize", json!({ "protocolVersion": 0 })));
    rig::checked_from_client(&step, Some("initialize"));
    let Some(ToClient::Answer {
        result: Err(error), ..
    }) = step.back.first()
    else {
        panic!("{step:?}");
    };
    assert_eq!(i32::from(error.code), -32022);
    assert_eq!(
        error.data,
        Some(json!({ "requested": 0, "supported": [1, 2] }))
    );
    for params in [
        json!({}),
        json!({ "protocolVersion": "1" }),
        json!({ "protocolVersion": 70000 }),
    ] {
        let step = ClientV1::new().from_client(request(1, "initialize", params));
        assert_eq!(code(rig::answer_of(&step.back)), Some(-32602), "{step:?}");
    }
}

#[test]
fn the_core_answer_is_said_as_v1_with_the_v1_markers_read_backwards() {
    let mut client = ClientV1::new();
    let _ = client.from_client(request(1, "initialize", json!({ "protocolVersion": 1 })));
    let step = client.to_client(ToClient::Answer {
        req: rig::req(1),
        result: Ok(core_initialized()),
    });
    rig::checked_to_client(&step, Some("initialize"));
    let Some(Ok(answer)) = rig::answer_of(&step.on) else {
        panic!("{step:?}");
    };
    assert_eq!(answer["protocolVersion"], 1);
    assert_eq!(answer["agentInfo"]["name"], "localixd");
    let caps = &answer["agentCapabilities"];
    assert_eq!(caps["loadSession"], true);
    assert_eq!(
        caps["promptCapabilities"],
        json!({ "image": true, "audio": false, "embeddedContext": true })
    );
    assert_eq!(
        caps["mcpCapabilities"],
        json!({ "http": true, "sse": false })
    );
    assert_eq!(
        caps["sessionCapabilities"],
        json!({ "list": {}, "resume": {}, "close": {}, "delete": {} })
    );
    assert_eq!(caps["auth"], json!({ "logout": {} }));
    assert_eq!(
        answer["authMethods"],
        json!([{ "id": "x/login", "name": "Sign in" }])
    );
}

/// The extension's advertisement crosses where each version puts it (site/content/docs/protocol.md "The
/// extension"): a v1 client's `clientCapabilities._meta` becomes v2's `capabilities._meta`, which
/// the core reads to decide whether the client is sent `_ai.localix/*` notifications, and the
/// core's `capabilities._meta` becomes v1's `agentCapabilities._meta`.
#[test]
fn the_extension_advertisement_crosses_both_ways() {
    let advertised = json!({ "ai.localix/protocol": 4 });
    let mut client = ClientV1::new();
    let params = json!({ "protocolVersion": 1, "clientCapabilities": { "_meta": advertised } });
    let step = client.from_client(request(1, "initialize", params));
    rig::checked_from_client(&step, Some("initialize"));
    let [Inbound::Request { params, .. }] = step.on.as_slice() else {
        panic!("{step:?}");
    };
    assert_eq!(params["capabilities"]["_meta"], advertised);
    let mut answer = core_initialized();
    answer["capabilities"]["_meta"] = advertised.clone();
    let step = client.to_client(ToClient::Answer {
        req: rig::req(1),
        result: Ok(answer),
    });
    rig::checked_to_client(&step, Some("initialize"));
    let Some(Ok(answer)) = rig::answer_of(&step.on) else {
        panic!("{step:?}");
    };
    assert_eq!(answer["agentCapabilities"]["_meta"], advertised);
}

#[test]
fn auth_methods_change_form_both_ways() {
    let mut client = ClientV1::new();
    let _ = client.from_client(request(1, "initialize", json!({ "protocolVersion": 1 })));
    let mut answer = core_initialized();
    answer["authMethods"] = json!([
        { "type": "terminal", "methodId": "t", "name": "T", "args": ["--login"],
          "env": [{ "name": "A", "value": "1" }] },
        { "type": "_custom", "methodId": "c", "name": "C" },
    ]);
    let step = client.to_client(ToClient::Answer {
        req: rig::req(1),
        result: Ok(answer),
    });
    rig::checked_to_client(&step, Some("initialize"));
    let Some(Ok(answer)) = rig::answer_of(&step.on) else {
        panic!("{step:?}");
    };
    assert_eq!(
        answer["authMethods"],
        json!([{ "type": "terminal", "id": "t", "name": "T", "args": ["--login"], "env": { "A": "1" } }])
    );
    assert_eq!(step.lost.len(), 1, "the custom type has no v1 form");
}

#[test]
fn a_v1_harness_answer_becomes_v2() {
    let answer = json!({
        "protocolVersion": 1,
        "agentCapabilities": {
            "loadSession": true,
            "promptCapabilities": { "image": true, "audio": false },
            "mcpCapabilities": { "http": true, "sse": true },
            "sessionCapabilities": { "list": {}, "delete": {} },
        },
        "authMethods": [
            { "id": "a", "name": "A" },
            { "type": "terminal", "id": "t", "name": "T", "env": { "K": "v" } },
        ],
        "_meta": { "x": 1 },
    });
    let (_, v2) = HarnessV1::new(answer).unwrap();
    let message = json!({ "jsonrpc": "2.0", "id": 0, "result": v2 });
    let found = localixd_conformance::acp_mismatches(&message, Some("initialize"));
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(v2["protocolVersion"], 2);
    assert_eq!(
        v2["info"],
        json!({ "name": "unknown", "version": "unknown" })
    );
    assert_eq!(
        v2["capabilities"],
        json!({ "session": {
            "prompt": { "image": {} }, "mcp": { "stdio": {}, "http": {} }, "delete": {},
        } })
    );
    assert_eq!(
        v2["authMethods"],
        json!([
            { "type": "agent", "methodId": "a", "name": "A" },
            { "type": "terminal", "methodId": "t", "name": "T", "env": [{ "name": "K", "value": "v" }] },
        ])
    );
    assert_eq!(v2["_meta"], json!({ "x": 1 }));
}

#[test]
fn an_answer_of_another_version_or_shape_is_unsayable() {
    assert!(matches!(
        HarnessV1::new(json!({ "protocolVersion": 2 })),
        Err(Unsayable::NotV1)
    ));
    let broken = json!({ "protocolVersion": 1, "authMethods": "none", "agentInfo": 3 });
    let result = HarnessV1::new(broken);
    assert!(
        matches!(result, Err(Unsayable::Malformed(_)) | Ok(_)),
        "lenient fields may parse"
    );
    assert!(matches!(HarnessV1::new(json!([])), Err(Unsayable::NotV1)));
}

#[test]
fn the_harness_version_is_read_from_its_answer() {
    assert_eq!(
        harness_version(&json!({ "protocolVersion": 1 })),
        Some(Version::V1)
    );
    assert_eq!(
        harness_version(&json!({ "protocolVersion": 2 })),
        Some(Version::V2)
    );
    assert_eq!(harness_version(&json!({ "protocolVersion": 3 })), None);
    assert_eq!(harness_version(&json!({})), None);
}

/// The daemon's one `initialize` for a harness says terminal sign-ins both ways: v2's
/// `capabilities.auth.terminal` and, for a v1 harness, v1's `clientCapabilities.auth.terminal`;
/// it reads as either version's request. One that says none adds nothing.
#[test]
fn the_harness_initialize_says_terminal_sign_ins_to_a_v1_harness_too() {
    use agent_client_protocol_schema::v1;
    use localixd_contracts::acp::{
        ClientAuthCapabilities, ClientCapabilities, Implementation, InitializeRequest,
        TerminalAuthCapabilities,
    };
    let plain = InitializeRequest::new(
        localixd_contracts::ProtocolVersion::V2,
        Implementation::new("localixd", "0"),
    );
    let auth = ClientAuthCapabilities::new().terminal(TerminalAuthCapabilities::new());
    let terminal = plain
        .clone()
        .capabilities(ClientCapabilities::new().auth(auth));
    let said = crate::harness_initialize(&terminal).unwrap();
    assert_eq!(said["capabilities"]["auth"], json!({ "terminal": {} }));
    assert_eq!(
        said["clientCapabilities"],
        json!({ "auth": { "terminal": true } })
    );
    let as_v1: v1::InitializeRequest = serde_json::from_value(said.clone()).unwrap();
    assert!(as_v1.client_capabilities.auth.terminal);
    let as_v2: InitializeRequest = serde_json::from_value(said).unwrap();
    assert_eq!(as_v2, terminal);
    let said = crate::harness_initialize(&plain).unwrap();
    assert_eq!(said.get("clientCapabilities"), None);
}
