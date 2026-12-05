//! What a client's connection still owes it: the responder of each request it sent and the core
//! has not answered yet, and which of them wait on a turn's end. When the client's input ends
//! (ACP's stdio transport, "Shutdown"), the connection answers every request it read (D3) but
//! does not hold the daemon for a turn (D6): a turn's end is owed only to an ACP v1 client, whose
//! `session/prompt` is answered when its turn ends (v2's is answered at once, the turn living in
//! `state_update`). The version is read from the connection's own `initialize` answer as it goes
//! out: the shell negotiated it (D3), this only sees which.

use std::collections::BTreeMap;

use agent_client_protocol::{RawJsonRpcId, Responder};
use localixd_contracts::frame::ReqId;
use serde_json::Value;

/// What a request is, as far as the client's input ending is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `initialize`: its answer says the connection's version.
    Initialize,
    /// `session/prompt`: a turn's end, for a v1 client.
    Prompt,
    /// Anything else, answered within its own bounded wait (S6).
    Other,
}

impl Kind {
    /// The kind of a request by its method.
    pub(crate) fn of(method: &str) -> Self {
        match method {
            "initialize" => Self::Initialize,
            "session/prompt" => Self::Prompt,
            _ => Self::Other,
        }
    }
}

/// The requests a client's connection has not answered yet.
#[derive(Default)]
pub(crate) struct Owed {
    kept: BTreeMap<ReqId, (Box<Responder<Value>>, Kind)>,
    /// Whether the connection speaks ACP v1, as its `initialize` was answered.
    v1: bool,
}

impl Owed {
    /// Keeps a request's responder until its answer.
    pub(crate) fn keep(&mut self, req: ReqId, responder: Box<Responder<Value>>, kind: Kind) {
        self.kept.insert(req, (responder, kind));
    }

    /// The responder of `req`, answered with `result`; none when it was answered already.
    pub(crate) fn take(
        &mut self,
        req: ReqId,
        result: &Result<Value, impl Sized>,
    ) -> Option<Box<Responder<Value>>> {
        let (responder, kind) = self.kept.remove(&req)?;
        if kind == Kind::Initialize
            && let Ok(answer) = result
        {
            self.v1 = answer.get("protocolVersion").and_then(Value::as_u64) == Some(1);
        }
        Some(responder)
    }

    /// The client's own wire id of `req`, while it is owed (a question tied to it, `ids`).
    pub(crate) fn wire_id(&self, req: ReqId) -> Option<RawJsonRpcId> {
        self.kept
            .get(&req)
            .map(|(responder, _)| responder.id().clone())
    }

    /// Whether every request still owed waits on a turn's end (none owed included).
    pub(crate) fn only_turns(&self) -> bool {
        self.kept
            .values()
            .all(|(_, kind)| self.v1 && *kind == Kind::Prompt)
    }

    /// Whether nothing is owed.
    pub(crate) fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }
}
