//! One ACP message as it crosses between the `acp` adapter and the core: the JSON-RPC envelope
//! taken off (ids, the version rule, cancellation are the SDK's), what is left named by our own
//! numbers. A frame is what the wire carried, so its method is the wire's text; the core turns it
//! into a closed call at its edge (`localixd_core::route`) and never branches on the text.
//!
//! Two numbers stand for requests, each never reused within a connection: [`ReqId`] for a request
//! the peer sent (the adapter keeps its responder), [`AskId`] for one the core sent (the core
//! keeps what it waits for). Frames toward a client ([`ToClient`]) and toward a harness
//! ([`ToHarness`]) are separate types: a harness is never sent a client's frame (P3).

use crate::acp::{Error, InitializeRequest};

/// A request a peer sent on one connection, numbered by the adapter in the order it came.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReqId(u64);

impl ReqId {
    /// The adapter's number for a request; never reused within its connection.
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// A request the core sent, numbered by the core; never reused within a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AskId(u64);

impl AskId {
    /// The core's number for a request it sent.
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// What came in on a connection, a client's or a harness's.
#[derive(Debug, Clone, PartialEq)]
pub enum Inbound {
    /// A request; its answer goes back with the same [`ReqId`].
    Request {
        /// The adapter's number for it.
        req: ReqId,
        /// The method, as the wire named it.
        method: String,
        /// Its params, `null` when it had none.
        params: serde_json::Value,
    },
    /// A notification.
    Notification {
        /// The method, as the wire named it.
        method: String,
        /// Its params, `null` when it had none.
        params: serde_json::Value,
    },
    /// The answer to a request the core sent.
    Answer {
        /// The core's number for the request.
        ask: AskId,
        /// Its result, or the error the peer (or the SDK, for a connection gone) gave.
        result: Result<serde_json::Value, Error>,
    },
    /// The connection is closed: nothing more comes in, nothing more can go out.
    Closed,
}

/// A frame the core sends a client.
#[derive(Debug, Clone, PartialEq)]
pub enum ToClient {
    /// The answer to the client's request `req`.
    Answer {
        /// The request answered.
        req: ReqId,
        /// The result, or the error.
        result: Result<serde_json::Value, Error>,
    },
    /// A notification (`session/update`, `_ai.localix/*`).
    Notify {
        /// The method.
        method: &'static str,
        /// Its params.
        params: serde_json::Value,
    },
    /// A request the client is to answer (a permission, a form, an access question).
    Ask {
        /// The core's number for it.
        ask: AskId,
        /// The method.
        method: &'static str,
        /// Its params.
        params: serde_json::Value,
    },
    /// A request sent before that is no longer wanted (`$/cancel_request`): another client
    /// answered it first.
    Withdraw(AskId),
}

/// A frame the core sends a harness.
#[derive(Debug, Clone, PartialEq)]
pub enum ToHarness {
    /// The first request of a harness connection, asking ACP v2: the shell reads the version the
    /// harness picks in its answer (v2 passes, v1 is translated, any other is answered as a
    /// refusal, [`LOWER_VERSION`]).
    Initialize {
        /// The core's number for it.
        ask: AskId,
        /// What the daemon says of itself as the harness's client.
        request: Box<InitializeRequest>,
    },
    /// A request (`session/new`, `session/prompt`, ...).
    Request {
        /// The core's number for it.
        ask: AskId,
        /// The method.
        method: &'static str,
        /// Its params.
        params: serde_json::Value,
    },
    /// A notification (`session/cancel`).
    Notify {
        /// The method.
        method: &'static str,
        /// Its params.
        params: serde_json::Value,
    },
    /// The answer to the harness's request `req` (a permission, a file read).
    Answer {
        /// The request answered.
        req: ReqId,
        /// The result, or the error.
        result: Result<serde_json::Value, Error>,
    },
}

/// The code an [`Inbound::Answer`] to [`ToHarness::Initialize`] carries when the harness picked
/// a version the daemon does not speak (neither 2 nor 1): ACP's `-32022`, as a v2 agent refusing
/// the harness would say it, so the core reads one code for "this harness speaks another
/// version" (D3). Its `data` names the version picked in `supported`.
pub const LOWER_VERSION: i32 = -32022;
