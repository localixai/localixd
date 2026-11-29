//! What every test holds a frame to: its JSON-RPC message built around it and checked against
//! the official schema of the version it goes in (`localixd_conformance`), or, for a v2 message
//! a client sends (the suite's v2 check reads messages a daemon sends), parsed by the schema
//! crate's v2 dispatch by its method.

use agent_client_protocol_schema::v2;
use localixd_conformance::{Direction, acp_mismatches, acp_v1_mismatches};
use localixd_contracts::acp::Error;
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient, ToHarness};
use serde_json::{Value, json};

pub(super) const fn req(n: u64) -> ReqId {
    ReqId::new(n)
}

pub(super) const fn ask(n: u64) -> AskId {
    AskId::new(n)
}

/// A request from a peer.
pub(super) fn request(n: u64, method: &str, params: Value) -> Inbound {
    Inbound::Request {
        req: req(n),
        method: method.into(),
        params,
    }
}

/// A notification from a peer.
pub(super) fn note(method: &str, params: Value) -> Inbound {
    Inbound::Notification {
        method: method.into(),
        params,
    }
}

/// A `session/update` notification's params.
pub(super) fn update(session: &str, update: Value) -> Value {
    let mut params = serde_json::Map::new();
    params.insert("sessionId".into(), session.into());
    params.insert("update".into(), update);
    Value::Object(params)
}

fn response(id: u64, result: &Result<Value, Error>) -> Value {
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    }
}

fn message(id: Option<u64>, method: &str, params: &Value) -> Value {
    match id {
        Some(id) => json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
        None => json!({ "jsonrpc": "2.0", "method": method, "params": params }),
    }
}

fn clean(found: &[String], frame: &dyn std::fmt::Debug) {
    assert!(found.is_empty(), "{found:#?}\nin {frame:#?}");
}

/// A frame for a v1 client: v1's schema, the daemon as its agent.
pub(super) fn v1_to_client(frame: &ToClient, answering: Option<&str>) {
    let message = match frame {
        ToClient::Answer { req, result } => response(req.get(), result),
        ToClient::Notify { method, params } => message(None, method, params),
        ToClient::Ask {
            ask,
            method,
            params,
        } => message(Some(ask.get()), method, params),
        ToClient::Withdraw(ask) => {
            message(None, "$/cancel_request", &json!({ "requestId": ask.get() }))
        }
    };
    clean(
        &acp_v1_mismatches(Direction::FromDaemon, &message, answering),
        frame,
    );
}

/// A frame for a v1 harness: v1's schema, the daemon as its client.
pub(super) fn v1_to_harness(frame: &ToHarness, answering: Option<&str>) {
    let message = match frame {
        ToHarness::Answer { req, result } => response(req.get(), result),
        ToHarness::Notify { method, params } => message(None, method, params),
        ToHarness::Request {
            ask,
            method,
            params,
        } => message(Some(ask.get()), method, params),
        ToHarness::Initialize { ask, request } => {
            message(Some(ask.get()), "initialize", &json!(request))
        }
    };
    clean(
        &acp_v1_mismatches(Direction::ToDaemon, &message, answering),
        frame,
    );
}

/// A v2 frame the core reads as an agent's (from a harness, or the translator for one): v2's
/// schema by method.
pub(super) fn v2_from_agent(frame: &Inbound, answering: Option<&str>) {
    let message = match frame {
        Inbound::Answer { ask, result } => response(ask.get(), result),
        Inbound::Notification { method, params } => message(None, method, params),
        Inbound::Request {
            req,
            method,
            params,
        } => message(Some(req.get()), method, params),
        Inbound::Closed => return,
    };
    clean(&acp_mismatches(&message, answering), frame);
}

/// A v2 frame the core reads as a client's (from a v1 client, through the translator): parsed by
/// v2's dispatch for its method, so a wrong shape fails.
pub(super) fn v2_from_client(frame: &Inbound, answering: Option<&str>) {
    match frame {
        Inbound::Request { method, params, .. } if !method.starts_with('_') => {
            let parsed = v2::ClientRequest::from_method_and_params(method, params);
            assert!(parsed.is_ok(), "{parsed:?}\nin {frame:#?}");
        }
        Inbound::Notification { method, params } if !method.starts_with('_') => {
            let parsed = v2::ClientNotification::from_method_and_params(method, params);
            assert!(parsed.is_ok(), "{parsed:?}\nin {frame:#?}");
        }
        Inbound::Answer {
            result: Ok(result), ..
        } => {
            let method = answering.unwrap_or_default();
            let parsed = v2::ClientResponse::from_method_and_result(method, result.clone());
            assert!(parsed.is_ok(), "{parsed:?}\nin {frame:#?}");
        }
        Inbound::Request { .. }
        | Inbound::Notification { .. }
        | Inbound::Answer { .. }
        | Inbound::Closed => {}
    }
}

/// The result of the one answer in `frames`.
pub(super) fn answer_of(frames: &[ToClient]) -> Option<&Result<Value, Error>> {
    frames.iter().find_map(|frame| match frame {
        ToClient::Answer { result, .. } => Some(result),
        ToClient::Notify { .. } | ToClient::Ask { .. } | ToClient::Withdraw(_) => None,
    })
}

/// The `update` of every `session/update` in `frames`.
pub(super) fn updates_to_client(frames: &[ToClient]) -> Vec<Value> {
    frames
        .iter()
        .filter_map(|frame| match frame {
            ToClient::Notify {
                method: "session/update",
                params,
            } => Some(params["update"].clone()),
            ToClient::Notify { .. }
            | ToClient::Answer { .. }
            | ToClient::Ask { .. }
            | ToClient::Withdraw(_) => None,
        })
        .collect()
}

/// The `update` of every `session/update` the core reads in `frames`.
pub(super) fn updates_to_core(frames: &[Inbound]) -> Vec<Value> {
    frames
        .iter()
        .filter_map(|frame| match frame {
            Inbound::Notification { method, params } if method == "session/update" => {
                Some(params["update"].clone())
            }
            Inbound::Notification { .. }
            | Inbound::Request { .. }
            | Inbound::Answer { .. }
            | Inbound::Closed => None,
        })
        .collect()
}

/// The code of an error answer.
pub(super) fn code(result: Option<&Result<Value, Error>>) -> Option<i32> {
    match result? {
        Ok(_) => None,
        Err(error) => Some(error.code.into()),
    }
}

/// The core's v2 answer to `initialize`, as the daemon gives it.
pub(super) fn core_initialized() -> Value {
    json!({
        "protocolVersion": 2,
        "info": { "name": "localixd", "version": "0.1.0" },
        "capabilities": {
            "session": {
                "prompt": { "image": {}, "embeddedContext": {} },
                "mcp": { "stdio": {}, "http": {} },
                "delete": {},
            },
        },
        "authMethods": [{ "type": "agent", "methodId": "x/login", "name": "Sign in" }],
    })
}

/// A v1 client that advertised `caps`, past `initialize`.
pub(super) fn client(caps: Value) -> crate::ClientV1 {
    let mut client = crate::ClientV1::new();
    let mut params = json!({ "protocolVersion": 1 });
    params["clientCapabilities"] = caps;
    let step = client.from_client(request(0, "initialize", params));
    assert_eq!(step.on.len(), 1, "{step:?}");
    let step = client.to_client(ToClient::Answer {
        req: req(0),
        result: Ok(core_initialized()),
    });
    assert_eq!(step.on.len(), 1, "{step:?}");
    client
}

/// A v1 harness that advertised `caps`, past `initialize`.
pub(super) fn harness(caps: Value) -> crate::HarnessV1 {
    let mut answer =
        json!({ "protocolVersion": 1, "agentInfo": { "name": "agent", "version": "1.0.0" } });
    answer["agentCapabilities"] = caps;
    crate::HarnessV1::new(answer).unwrap().0
}

/// Every frame of a step for a v1 client checked, and each frame for the core.
pub(super) fn checked_to_client(step: &crate::Step<ToClient, Inbound>, answering: Option<&str>) {
    for frame in &step.on {
        v1_to_client(frame, answering);
    }
    for frame in &step.back {
        v2_from_client(frame, answering);
    }
}

/// Every frame of a step from a v1 client checked.
pub(super) fn checked_from_client(step: &crate::Step<Inbound, ToClient>, answering: Option<&str>) {
    for frame in &step.on {
        v2_from_client(frame, answering);
    }
    for frame in &step.back {
        v1_to_client(frame, answering);
    }
}

/// Every frame of a step for a v1 harness checked.
pub(super) fn checked_to_harness(step: &crate::Step<ToHarness, Inbound>, answering: Option<&str>) {
    for frame in &step.on {
        v1_to_harness(frame, answering);
    }
    for frame in &step.back {
        v2_from_agent(frame, answering);
    }
}

/// Every frame of a step from a v1 harness checked.
pub(super) fn checked_from_harness(
    step: &crate::Step<Inbound, ToHarness>,
    answering: Option<&str>,
) {
    for frame in &step.on {
        v2_from_agent(frame, answering);
    }
    for frame in &step.back {
        v1_to_harness(frame, answering);
    }
}

/// The checks are not vacuous: a v1 `tool_call` without its title fails v1's schema.
#[test]
#[should_panic(expected = "session/update: data.update")]
fn the_v1_check_refuses_what_v1_rejects() {
    let update = update(
        "s1",
        json!({ "sessionUpdate": "tool_call", "toolCallId": "t" }),
    );
    v1_to_client(
        &ToClient::Notify {
            method: "session/update",
            params: update,
        },
        None,
    );
}

/// The checks are not vacuous: a v2 chunk without its `messageId` fails v2's schema.
#[test]
#[should_panic(expected = "session/update: data.update")]
fn the_v2_check_refuses_what_v2_rejects() {
    let chunk = json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "a" } });
    v2_from_agent(&note("session/update", update("s1", chunk)), None);
}

/// The checks are not vacuous: a v2 client request of the wrong shape fails its parse.
#[test]
#[should_panic(expected = "InvalidPayload")]
fn the_v2_client_check_refuses_a_wrong_shape() {
    v2_from_client(
        &request(1, "session/prompt", json!({ "sessionId": "s1" })),
        None,
    );
}
