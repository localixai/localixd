//! Which ACP version each connection speaks, and the translator that speaks v1 for the core's v2
//! (D3). The core has one model, v2; a connection's frames reach it and leave it through its wire
//! here, in the shell's one task, so a connection's translator has one owner (P2). Pure: no I/O,
//! only frames in and frames out, so the daemon's shell and `localixd harness check` share it.
//!
//! The version is negotiated per connection by v2's rule (ACP v2 migration guide, "Version
//! negotiation" and "Supporting v1 and v2 side by side"): the agent selects the highest version it
//! supports at or below the one requested, and answers `-32022` with `requested` and `supported`
//! when there is none. So a client asking 1 is answered 1 and translated, one asking 2 or more is
//! answered 2 (a newer request normalized to v2 as the SDK's own v2 agents do, rust-sdk
//! `md/protocol-v2.md` "Version routing"), and one asking 0 is refused. Once selected, a
//! connection never switches: a repeat asking v1 on a v2 connection is refused as the SDK's v2
//! agent refuses it. The daemon asks a harness 2; one answering 2 is spoken to as it is, one
//! answering 1 is driven through [`HarnessV1`], and any other answer is refused with
//! [`LOWER_VERSION`] so the pool marks the harness `unsupported`.

use localixd_acp1::{ClientV1, HarnessV1, Step, Version, harness_version};
use localixd_contracts::acp::{Error, InitializeResponse};
use localixd_contracts::frame::{AskId, Inbound, LOWER_VERSION, ToClient, ToHarness};
use serde_json::{Value, json};

/// A client connection's version: not yet negotiated, v2 as the core speaks it, or v1 through
/// the translator.
#[derive(Debug, Default)]
pub enum ClientWire {
    /// No `initialize` has selected a version yet: frames pass, and the core refuses them.
    #[default]
    Opening,
    /// v2: frames pass unchanged.
    V2,
    /// v1: every frame goes through the translator.
    V1(Box<ClientV1>),
}

impl ClientWire {
    /// A frame the client sent: what the core takes (`on`) and what is answered at once (`back`).
    pub fn arrived(&mut self, frame: Inbound) -> Step<Inbound, ToClient> {
        if let Self::V1(codec) = self
            && !is_initialize(&frame)
        {
            return codec.from_client(frame);
        }
        let Inbound::Request {
            req,
            ref method,
            ref params,
        } = frame
        else {
            return passed(frame);
        };
        if method != "initialize" {
            return passed(frame);
        }
        let refuse = |error: Error| Step {
            on: Vec::new(),
            back: vec![ToClient::Answer {
                req,
                result: Err(error),
            }],
            lost: Vec::new(),
        };
        let Some(requested) = requested(params) else {
            return refuse(Error::invalid_params().data(json!({
                "protocolVersion": params.get("protocolVersion").cloned().unwrap_or(Value::Null)
            })));
        };
        match (&mut *self, requested) {
            (Self::V1(codec), 1..) => codec.from_client(frame),
            (Self::V2 | Self::Opening, 2) => {
                *self = Self::V2;
                passed(frame)
            }
            (Self::V2 | Self::Opening, 3..) => {
                *self = Self::V2;
                passed(normalized(frame))
            }
            (Self::V2, _) => refuse(unsupported(requested, &[2])),
            (Self::Opening, 1) => {
                let mut codec = Box::new(ClientV1::new());
                let step = codec.from_client(frame);
                *self = Self::V1(codec);
                step
            }
            // Below 1: no version this daemon speaks, on a connection not yet bound to v2.
            (Self::V1(_) | Self::Opening, _) => refuse(unsupported(requested, &[1, 2])),
        }
    }

    /// A frame of the core's for the client: what the client gets (`on`) and what goes back to
    /// the core (`back`).
    pub fn sending(&mut self, frame: ToClient) -> Step<ToClient, Inbound> {
        match self {
            Self::V1(codec) => codec.to_client(frame),
            Self::Opening | Self::V2 => passed(frame),
        }
    }
}

/// A harness connection's version: waiting for its answer to `initialize`, v2, or v1 through the
/// translator.
#[derive(Debug, Default)]
pub enum HarnessWire {
    /// The answer to `initialize` (the core's `ask` for it, once sent) decides.
    #[default]
    Opening,
    /// `initialize` is out as this ask.
    Asked(AskId),
    /// v2: frames pass unchanged.
    V2,
    /// v1: every frame goes through the translator.
    V1(Box<HarnessV1>),
}

impl HarnessWire {
    /// A frame of the core's for the harness: what the harness gets (`on`) and what goes back to
    /// the core (`back`).
    pub fn sending(&mut self, frame: ToHarness) -> Step<ToHarness, Inbound> {
        match (&mut *self, frame) {
            (Self::V1(codec), frame) => codec.to_harness(frame),
            (Self::Opening, ToHarness::Initialize { ask, request }) => {
                *self = Self::Asked(ask);
                // Said so that a v1 harness reads the capabilities too (`harness_initialize`).
                match localixd_acp1::harness_initialize(&request) {
                    Ok(params) => passed(ToHarness::Request {
                        ask,
                        method: "initialize",
                        params,
                    }),
                    Err(_unserializable) => passed(ToHarness::Initialize { ask, request }),
                }
            }
            (_, frame) => passed(frame),
        }
    }

    /// A frame the harness sent: what the core takes (`on`) and what is answered at once
    /// (`back`). The answer to `initialize` selects the version.
    pub fn arrived(&mut self, frame: Inbound) -> Step<Inbound, ToHarness> {
        match (&mut *self, frame) {
            (Self::V1(codec), frame) => codec.from_harness(frame),
            (Self::Asked(asked), Inbound::Answer { ask, result }) if *asked == ask => {
                let (wire, result) = negotiated(result);
                *self = wire;
                passed(Inbound::Answer { ask, result })
            }
            (_, frame) => passed(frame),
        }
    }
}

/// The version the harness's answer to `initialize` selects, and the answer the core reads: v2
/// as it came (once it parses as v2's `InitializeResponse`), v1 made v2 by the translator, any
/// other version refused with [`LOWER_VERSION`].
fn negotiated(result: Result<Value, Error>) -> (HarnessWire, Result<Value, Error>) {
    let answer = match result {
        Ok(answer) => answer,
        Err(error) => return (HarnessWire::Opening, Err(error)),
    };
    match harness_version(&answer) {
        Some(Version::V2) => match serde_json::from_value::<InitializeResponse>(answer.clone()) {
            Ok(_) => (HarnessWire::V2, Ok(answer)),
            Err(error) => (HarnessWire::Opening, Err(not_initialized(&error))),
        },
        Some(Version::V1) => match HarnessV1::new(answer) {
            Ok((codec, v2)) => (HarnessWire::V1(Box::new(codec)), Ok(v2)),
            Err(error) => (HarnessWire::Opening, Err(not_initialized(&error))),
        },
        None => {
            let picked = answer
                .get("protocolVersion")
                .cloned()
                .unwrap_or(Value::Null);
            let error = Error::new(LOWER_VERSION, "the harness speaks another ACP version")
                .data(json!({ "requested": 2, "supported": [picked] }));
            (HarnessWire::Opening, Err(error))
        }
    }
}

/// An answer to `initialize` that is no answer of the version it names.
fn not_initialized(why: &dyn std::fmt::Display) -> Error {
    Error::internal_error().data(format!("the harness's initialize answer: {why}"))
}

/// The version an `initialize` asks: a whole number ACP's `ProtocolVersion` holds (`u16`), else
/// none (ACP v2 initialization: missing, non-integer or out of range is `-32602`).
fn requested(params: &Value) -> Option<u16> {
    let number = params.get("protocolVersion")?.as_u64()?;
    u16::try_from(number).ok()
}

/// `-32022` naming the version asked and those this connection could select.
fn unsupported(requested: u16, supported: &[u16]) -> Error {
    Error::new(-32022, "Unsupported protocol version")
        .data(json!({ "requested": requested, "supported": supported }))
}

/// An `initialize` asking a version newer than 2, as v2: what parses under v2 is kept and a
/// missing `info` is an implementation named `unknown` (the SDK's rule for a v2 agent).
fn normalized(frame: Inbound) -> Inbound {
    let Inbound::Request {
        req,
        method,
        mut params,
    } = frame
    else {
        return frame;
    };
    if let Some(fields) = params.as_object_mut() {
        fields.insert("protocolVersion".into(), json!(2));
        if !fields.get("info").is_some_and(Value::is_object) {
            fields.insert(
                "info".into(),
                json!({ "name": "unknown", "version": "unknown" }),
            );
        }
    }
    Inbound::Request {
        req,
        method,
        params,
    }
}

/// Whether a frame is the client's `initialize`.
fn is_initialize(frame: &Inbound) -> bool {
    matches!(frame, Inbound::Request { method, .. } if method == "initialize")
}

/// A frame that passes unchanged.
fn passed<On, Back>(frame: On) -> Step<On, Back> {
    Step {
        on: vec![frame],
        back: Vec::new(),
        lost: Vec::new(),
    }
}

#[cfg(test)]
mod tests;
