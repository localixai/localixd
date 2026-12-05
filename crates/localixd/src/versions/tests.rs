//! Negotiation per connection (D3): what each `initialize` selects, client side and harness side,
//! and that a selected connection never switches.

use localixd_contracts::frame::{AskId, Inbound, LOWER_VERSION, ReqId, ToClient, ToHarness};
use serde_json::{Value, json};

use super::{ClientWire, HarnessWire};

fn initialize(version: &Value) -> Inbound {
    Inbound::Request {
        req: ReqId::new(1),
        method: "initialize".into(),
        params: json!({
            "protocolVersion": version,
            "info": { "name": "c", "version": "1" },
            "clientInfo": { "name": "c", "version": "1" },
            "capabilities": {}
        }),
    }
}

/// The error answered at once, if the step answered one.
fn refused(step: &localixd_acp1::Step<Inbound, ToClient>) -> Option<Value> {
    step.back.iter().find_map(|frame| match frame {
        ToClient::Answer {
            result: Err(error), ..
        } => Some(json!({
            "code": i32::from(error.code), "data": error.data
        })),
        ToClient::Answer { .. }
        | ToClient::Notify { .. }
        | ToClient::Ask { .. }
        | ToClient::Withdraw(_) => None,
    })
}

#[test]
fn a_client_asking_two_is_v2_and_its_initialize_passes_unchanged() {
    let mut wire = ClientWire::default();
    let step = wire.arrived(initialize(&json!(2)));
    assert_eq!(step.on, vec![initialize(&json!(2))]);
    assert!(matches!(wire, ClientWire::V2));
}

#[test]
fn a_client_asking_a_newer_version_is_answered_as_v2() {
    let mut wire = ClientWire::default();
    let step = wire.arrived(initialize(&json!(7)));
    let Some(Inbound::Request { params, .. }) = step.on.first() else {
        panic!("not passed: {step:?}");
    };
    assert_eq!(params["protocolVersion"], json!(2));
    assert!(matches!(wire, ClientWire::V2));
}

#[test]
fn a_client_asking_one_is_translated_and_the_core_reads_v2() {
    let mut wire = ClientWire::default();
    let step = wire.arrived(initialize(&json!(1)));
    assert!(matches!(wire, ClientWire::V1(_)));
    let Some(Inbound::Request { params, .. }) = step.on.first() else {
        panic!("the core got nothing: {step:?}");
    };
    assert_eq!(params["protocolVersion"], json!(2));
    assert!(params["info"].is_object(), "{params}");
}

#[test]
fn a_client_asking_zero_is_refused_naming_both_versions_and_may_ask_again() {
    let mut wire = ClientWire::default();
    let step = wire.arrived(initialize(&json!(0)));
    assert_eq!(step.on, Vec::new());
    assert_eq!(
        refused(&step),
        Some(json!({ "code": -32022, "data": { "requested": 0, "supported": [1, 2] } }))
    );
    assert!(matches!(wire, ClientWire::Opening));
    wire.arrived(initialize(&json!(2)));
    assert!(matches!(wire, ClientWire::V2));
}

#[test]
fn a_version_that_is_no_number_is_invalid_params() {
    for version in [json!("2"), json!(-1), json!(70_000), Value::Null] {
        let step = ClientWire::default().arrived(initialize(&version));
        assert_eq!(
            refused(&step).map(|error| error["code"].clone()),
            Some(json!(-32602))
        );
    }
}

#[test]
fn a_v2_connection_never_switches_to_v1() {
    let mut wire = ClientWire::default();
    wire.arrived(initialize(&json!(2)));
    let step = wire.arrived(initialize(&json!(1)));
    assert_eq!(
        refused(&step),
        Some(json!({ "code": -32022, "data": { "requested": 1, "supported": [2] } }))
    );
    assert!(matches!(wire, ClientWire::V2));
}

#[test]
fn frames_before_initialize_pass_for_the_core_to_refuse() {
    let mut wire = ClientWire::default();
    let frame = Inbound::Request {
        req: ReqId::new(1),
        method: "session/list".into(),
        params: json!({}),
    };
    assert_eq!(wire.arrived(frame.clone()).on, vec![frame]);
}

/// The harness's answer to the daemon's `initialize`, through a wire that sent it.
fn answered(answer: Value) -> (HarnessWire, Inbound) {
    let mut wire = HarnessWire::default();
    let request = localixd_contracts::acp::InitializeRequest::new(
        localixd_contracts::ProtocolVersion::V2,
        localixd_contracts::acp::Implementation::new("localixd", "0"),
    );
    let ask = AskId::new(1);
    wire.sending(ToHarness::Initialize {
        ask,
        request: Box::new(request),
    });
    let step = wire.arrived(Inbound::Answer {
        ask,
        result: Ok(answer),
    });
    let frame = step
        .on
        .into_iter()
        .next()
        .expect("the core hears the answer");
    (wire, frame)
}

#[test]
fn a_harness_answering_two_is_spoken_to_as_it_is() {
    let answer = json!({ "protocolVersion": 2, "info": { "name": "a", "version": "1" } });
    let (wire, frame) = answered(answer.clone());
    assert!(matches!(wire, HarnessWire::V2));
    assert_eq!(
        frame,
        Inbound::Answer {
            ask: AskId::new(1),
            result: Ok(answer)
        }
    );
}

#[test]
fn a_harness_answering_one_is_driven_through_the_translator() {
    let answer = json!({
        "protocolVersion": 1,
        "agentInfo": { "name": "a", "version": "1" },
        "agentCapabilities": { "loadSession": true }
    });
    let (wire, frame) = answered(answer);
    assert!(matches!(wire, HarnessWire::V1(_)));
    let Inbound::Answer { result: Ok(v2), .. } = frame else {
        panic!("not answered: {frame:?}");
    };
    assert_eq!(v2["protocolVersion"], json!(2));
    assert_eq!(v2["info"]["name"], json!("a"));
}

#[test]
fn a_harness_answering_another_version_is_refused_as_another_version() {
    let (wire, frame) = answered(json!({ "protocolVersion": 3, "info": {} }));
    assert!(matches!(wire, HarnessWire::Opening));
    let Inbound::Answer {
        result: Err(error), ..
    } = frame
    else {
        panic!("not refused: {frame:?}");
    };
    assert_eq!(i32::from(error.code), LOWER_VERSION);
    assert_eq!(
        error.data,
        Some(json!({ "requested": 2, "supported": [3] }))
    );
}

#[test]
fn a_v2_answer_of_the_wrong_shape_is_no_start() {
    let (wire, frame) = answered(json!({ "protocolVersion": 2 }));
    assert!(matches!(wire, HarnessWire::Opening));
    let Inbound::Answer {
        result: Err(error), ..
    } = frame
    else {
        panic!("not refused: {frame:?}");
    };
    assert_ne!(i32::from(error.code), LOWER_VERSION);
}

/// The daemon's `initialize` goes out as a request a v1 harness reads too: v1's terminal
/// sign-in marker beside v2's (`localixd_acp1::harness_initialize`).
#[test]
fn the_initialize_to_a_harness_carries_the_v1_marker() {
    use localixd_contracts::acp::{
        ClientAuthCapabilities, ClientCapabilities, Implementation, InitializeRequest,
        TerminalAuthCapabilities,
    };
    let auth = ClientAuthCapabilities::new().terminal(TerminalAuthCapabilities::new());
    let request = InitializeRequest::new(
        localixd_contracts::ProtocolVersion::V2,
        Implementation::new("localixd", "0"),
    )
    .capabilities(ClientCapabilities::new().auth(auth));
    let mut wire = HarnessWire::default();
    let step = wire.sending(ToHarness::Initialize {
        ask: AskId::new(1),
        request: Box::new(request),
    });
    let [
        ToHarness::Request {
            ask,
            method,
            params,
        },
    ] = step.on.as_slice()
    else {
        panic!("not one request: {:?}", step.on);
    };
    assert_eq!((*ask, *method), (AskId::new(1), "initialize"));
    assert_eq!(
        params["clientCapabilities"],
        json!({ "auth": { "terminal": true } })
    );
    assert!(matches!(wire, HarnessWire::Asked(_)));
}
