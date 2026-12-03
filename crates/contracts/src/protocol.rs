//! How the daemon stands to each piece of ACP v2: every method,
//! kind of update, turn state, content type, capability and enum of the official schema has a
//! row, and what a row says is what the daemon does (D3). `tests/protocol.rs` fails when the
//! schema crate names a piece no table decides, or a table decides one it does not name. The
//! rows are the daemon's decisions; what it serves of them so far is what the conformance suite
//! holds.

use crate::access::Capability;

mod access;
mod enums;
mod methods;
mod tags;

pub use access::{AGENT_ACCESS_V2, EXTENSION_ACCESS};
pub use enums::{ENUMS_V2, EnumDecision};
pub use methods::{AGENT_METHODS_V2, CLIENT_METHODS_V2, EXTENSION_METHODS_V2, PROTOCOL_METHODS_V2};
pub use tags::{
    AGENT_CAPABILITIES_V2, CLIENT_CAPABILITIES_V2, CONTENT_V2, SESSION_UPDATES_V2, TURN_STATES_V2,
};

/// A rule of the daemon's `AGENTS.md` that refuses a piece by design.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleId {
    /// A design rule, `D<n>`.
    D(u8),
    /// A security rule, `S<n>`.
    S(u8),
}

/// How the daemon stands to one piece of ACP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Support {
    /// Served, honoured or advertised now, and covered by a test; a note says how.
    Done(Option<&'static str>),
    /// Not yet; what stands in the way.
    Todo(&'static str),
    /// Refused by design; the rule that refuses it, and why.
    Never(RuleId, &'static str),
}

impl Support {
    /// Whether it is served now.
    #[must_use]
    pub const fn done(self) -> bool {
        matches!(self, Self::Done(_))
    }
}

/// Served, with a note on how.
pub(crate) const fn done(note: &'static str) -> Support {
    Support::Done(Some(note))
}

/// Served, with nothing to add.
pub(crate) const DONE: Support = Support::Done(None);

/// Not yet.
pub(crate) const fn todo(why: &'static str) -> Support {
    Support::Todo(why)
}

/// An unstable piece of the draft the daemon has not taken up: unserved, unadvertised.
pub(crate) const UNSTABLE: Support = todo("unstable in the draft; taken up when a client needs it");

/// What a call touches, found in its params, for a scoped capability and for the device's
/// folders and harnesses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// Nothing named; a listing is filtered to what the device may read instead.
    Nothing,
    /// `sessionId`: the session's folder and harness.
    Session,
    /// `session`, and `cwd`, the folder it is opened in; MCP servers named also need
    /// `sessions.start`, and those that run here or reach this machine `mcp.local`.
    Open,
    /// `cwd` and the harness asked for in `_meta` (else the default); MCP servers as `open`.
    New,
    /// `session`, and the harness of a model that would move the session there.
    Option,
    /// `root`, a folder whose files the call reads or writes.
    Root,
    /// The harness asked for in `_meta` (else the default): a call passed through to it.
    Harness,
}

/// Who may call a method: the capability it needs and what the call touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MethodAccess {
    /// Any connection whose device is still granted may call it; why that is safe.
    Free(&'static str),
    /// The call needs the capability, for what the target finds in its params.
    Needs(Capability, Target),
}

/// The table's row for `key`.
#[must_use]
pub fn row<T: Copy>(table: &[(&'static str, T)], key: &str) -> Option<T> {
    table
        .iter()
        .find_map(|(name, value)| (*name == key).then_some(*value))
}
