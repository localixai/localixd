//! The daemon as one ACP v2 agent: what it says of itself at `initialize`, in the schema's own
//! types, with its `_meta` `ai.localix/daemon` (its version and protocol, every harness behind it,
//! what this connection's device may do). What it advertises is what the v2 tables call done
//! (`contracts::protocol`), and the `_ai.localix/*` extension under `capabilities._meta`
//! `ai.localix/protocol`; the client's own `capabilities._meta` says whether it takes the
//! extension's notifications and requests (`contracts::meta::PROTOCOL`, [`Speaks`]). The version is negotiated before any of this runs, by the shell's
//! wire (`crates/localixd/src/versions.rs`, D3): a v1 client's `initialize` reaches here made v2
//! by the translator, and its answer is made v1 on the way out.

use localixd_contracts::ProtocolVersion;
use localixd_contracts::acp::{
    AgentCapabilities, Implementation, InitializeRequest, InitializeResponse, McpCapabilities,
    McpHttpCapabilities, McpStdioCapabilities, PromptCapabilities,
    PromptEmbeddedContextCapabilities, PromptImageCapabilities, SessionCapabilities,
    SessionDeleteCapabilities, SessionOptionsCapabilities,
};
use localixd_contracts::meta::{
    DAEMON, DaemonMeta, LOCALIX_PROTOCOL, ProtocolNumber, advertised, advertisement,
};
use serde_json::Value;

use crate::access::touches::{Touched, Touches};
use crate::machine::{Caller, Event, HarnessCaller, Machine, Reply};
use crate::peers::{Speaks, Takes};
use crate::route::{Family, Parsed, params};
use crate::{ConnId, HarnessConn, World};

/// A request of the protocol's own.
#[derive(Debug, PartialEq)]
pub enum Call {
    /// `initialize`.
    Initialize(Box<InitializeRequest>),
}

impl Family for Call {
    fn parse(method: &str, given: Value) -> Parsed<Self> {
        match method {
            "initialize" => {
                Parsed::Mine(params(given).map(|request| Self::Initialize(Box::new(request))))
            }
            _ => Parsed::Other(given),
        }
    }

    fn method(&self) -> &'static str {
        match self {
            Self::Initialize(_) => "initialize",
        }
    }
}

/// The protocol's machine: it keeps nothing of its own; the peers keep who said `initialize`.
#[derive(Debug, Default)]
pub struct Protocol;

impl Machine for Protocol {
    type Call = Call;
    type Note = std::convert::Infallible;
    type Waiting = std::convert::Infallible;
    type Due = std::convert::Infallible;
    type HarnessCall = crate::machine::Unfilled;
    type HarnessNote = crate::machine::Unfilled;

    fn call(&mut self, world: &mut World, from: Caller, call: Call) {
        match call {
            Call::Initialize(request) => {
                world.peers.initialized(from.conn, speaks(&request));
                world.peers.taking(from.conn, takes(&request));
                let answer = initialize_response(world, from.conn)
                    .and_then(|response| world.serialized(&response))
                    .map(with_auth_methods);
                let ready = answer.is_ok();
                world.answer(from.conn, from.req, answer);
                if ready {
                    world.emit(Event::Peer(from.conn));
                }
            }
        }
    }

    fn note(&mut self, _world: &mut World, _conn: ConnId, note: Self::Note) {
        match note {}
    }

    fn harness_call(&mut self, _world: &mut World, _from: HarnessCaller, _call: Self::HarnessCall) {
    }

    fn harness_note(&mut self, _world: &mut World, _conn: HarnessConn, _note: Self::HarnessNote) {}

    fn answered(&mut self, _world: &mut World, waiting: Self::Waiting, _reply: Reply) {
        match waiting {}
    }

    fn due(&mut self, _world: &mut World, due: Self::Due) {
        match due {}
    }

    fn event(&mut self, _world: &mut World, _event: &Event) {}

    fn closed(&mut self, _world: &mut World, _conn: ConnId) {}
}

/// The answer with `authMethods` said even when there are none, where the schema crate leaves an
/// empty list out: the wire says `"authMethods": []`, after `capabilities`, and the wire is the
/// contract (plan section 1).
fn with_auth_methods(answer: Value) -> Value {
    let Value::Object(fields) = answer else {
        return answer;
    };
    if fields.contains_key("authMethods") {
        return Value::Object(fields);
    }
    let mut ordered = serde_json::Map::with_capacity(fields.len() + 1);
    for (key, value) in fields {
        let after = key == "capabilities";
        ordered.insert(key, value);
        if after {
            ordered.insert("authMethods".to_owned(), Value::Array(Vec::new()));
        }
    }
    Value::Object(ordered)
}

/// The answer to a v2 `initialize` on `conn`.
fn initialize_response(
    world: &mut World,
    conn: ConnId,
) -> Result<InitializeResponse, localixd_contracts::acp::Error> {
    let daemon = DaemonMeta {
        version: world.version().to_owned(),
        protocol: ProtocolNumber::new(u64::from(LOCALIX_PROTOCOL))
            .map_err(|_out_of_range| localixd_contracts::acp::Error::internal_error())?,
        harnesses: world
            .pool()
            .entries()
            .iter()
            .map(|entry| entry.summary.clone())
            .collect(),
        access: world.peers().get(conn).map(|peer| peer.grant().clone()),
    };
    let mut meta = serde_json::Map::new();
    meta.insert(DAEMON.to_owned(), world.serialized(&daemon)?);
    let session = SessionCapabilities::new()
        .prompt(
            PromptCapabilities::new()
                .image(PromptImageCapabilities::new())
                .embedded_context(PromptEmbeddedContextCapabilities::new()),
        )
        .mcp(
            McpCapabilities::new()
                .stdio(McpStdioCapabilities::new())
                .http(McpHttpCapabilities::new()),
        )
        .delete(SessionDeleteCapabilities::new())
        .options(SessionOptionsCapabilities::new());
    Ok(InitializeResponse::new(
        ProtocolVersion::V2,
        Implementation::new("localixd", world.version().to_owned()).title("Localix"),
    )
    .capabilities(
        AgentCapabilities::new()
            .session(session)
            .meta(advertisement()),
    )
    .meta(meta))
}

/// What a client's `initialize` advertised of the extension: [`Speaks::Extension`] when its
/// `capabilities._meta` names `ai.localix/protocol` with a protocol number (a v1 client's
/// `clientCapabilities._meta`, carried here by the translator).
fn speaks(request: &InitializeRequest) -> Speaks {
    match advertised(request.capabilities.meta.as_ref()) {
        Some(_protocol) => Speaks::Extension,
        None => Speaks::Plain,
    }
}

/// What a client's `initialize` said it takes of a harness's questions beyond permissions
/// (`capabilities.elicitation`): form support "exists only when `form` is explicitly present
/// and non-null", and so for `url` (<https://agentclientprotocol.com/protocol/v2/draft/elicitation>).
fn takes(request: &InitializeRequest) -> Takes {
    request
        .capabilities
        .elicitation
        .as_ref()
        .map_or_else(Takes::default, |elicitation| Takes {
            form: elicitation.form.is_some(),
            url: elicitation.url.is_some(),
        })
}

/// `initialize` touches nothing (its row is free).
impl Touches for Call {
    fn touches(&self) -> Touched<'_> {
        Touched::NOTHING
    }
}
