//! The daemon's types, layer 0 (AGENTS.md R1): what every other crate speaks in, depending on no
//! crate of ours.
//!
//! - [`acp`]: ACP v2, the official schema crate's types, the core's one model of the protocol
//!   (D3; a v1 peer is spoken to through the translator crate `acp1`, at the edge).
//! - [`ext`]: our additions, methods `_ai.localix/*` with their params and results, the
//!   notifications, the error data; [`meta`]: our `_meta` keys `ai.localix/*` and their shapes.
//! - [`stream`]: how a session's stream is numbered and resumed (cursors, history marks, tails).
//! - [`access`]: capabilities, decisions and grants; [`link_e2e`]: the clear bytes of a link
//!   stream; [`protocol`]: how the daemon stands to every piece of ACP v2.
//! - [`ids`], [`wire`], [`time`]: newtypes parsed once at the edge (api-parse-dont-validate,
//!   type-newtype-ids), and the one clock value the core is given (P1).
//! - [`store`]: the store port and its records; [`frame`]: one ACP message as it crosses between
//!   the `acp` adapter and the core, its envelope taken off.
//!
//! The contract's JSON Schema (`tests/fixtures/ai.localix.schema.json`) is the source of truth:
//! `tests/schema.rs` holds every type here to that schema both ways, and `tests/acp_drift.rs`
//! holds the schema crate's types to the schema of the TypeScript SDK the web reads.

/// The version-neutral protocol number (`initialize`'s `protocolVersion`), outside `acp`.
pub use agent_client_protocol_schema::ProtocolVersion;
pub use agent_client_protocol_schema::v2 as acp;

pub mod access;
pub mod ext;
pub mod frame;
pub mod ids;
pub mod link_e2e;
pub mod meta;
pub mod protocol;
pub mod store;
pub mod stream;
pub mod time;
pub mod wire;
