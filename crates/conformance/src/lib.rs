//! Black-box conformance (AGENTS.md V3): the daemon binary started as a person starts it, with
//! the test kit's fake agent as its one harness ([`agents`]), driven over its real transport,
//! every message it sends checked against the official schema of the ACP version its connection
//! speaks ([`Version`]: v2, or stable v1 through the daemon's translator), and its whole
//! conversation compared with its recorded trace ([`golden`]): the traces are the contract.
//!
//! Test code only: it blocks, spawns threads and reads files as it likes; working code never
//! depends on it (R5).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    reason = "test code: a broken fixture is the test's failure (clippy.toml allows this in #[test] fns only)"
)]
pub mod agents;
mod daemon;
pub mod golden;
mod home;
pub mod live;
pub mod relay;
mod schema;
pub mod serve;
mod stdio;
mod trace;

/// The SDK's stable ACP v1 types (`agent-client-protocol-schema` 1.22.0), which a v1 case and
/// `live --acp 1` build their messages from; the contract re-exports v2 alone.
pub use agent_client_protocol_schema::v1 as acp_v1;
pub use agents::{fake_agent, fault_agent};
pub use daemon::{Daemon, Version};
pub use home::Home;
pub use relay::{Closed, Received, Relay, StreamEnd, Tamper, Way};
pub use serve::{Ran, Serve};
pub use trace::{Direction, Trace};

/// Why a case did not pass: what was expected, and what came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure(pub String);

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A case's outcome.
pub type Outcome = Result<(), Failure>;

/// Fails a case with `why` unless `holds`.
///
/// # Errors
/// The [`Failure`] saying `why`.
pub fn ensure(holds: bool, why: impl FnOnce() -> String) -> Outcome {
    if holds { Ok(()) } else { Err(Failure(why())) }
}

/// What does not match the official ACP v2 schema in a message an agent sent (the daemon to its
/// client, or a harness to the daemon), or under a method or `_meta` key of ours in
/// `ai.localix.schema.json`; `answering` is the method of the request a response answers.
#[must_use]
pub fn acp_mismatches(message: &serde_json::Value, answering: Option<&str>) -> Vec<String> {
    schema::acp_v2().mismatches(message, answering)
}

/// What does not match stable ACP v1's schema in a message that went `direction` on a v1
/// connection (from the daemon to a v1 client, or to a v1 harness as [`Direction::ToDaemon`]
/// reads it: the side that handles it is the agent's), or under a method or `_meta` key of ours;
/// `answering` is the method of the request a response answers.
#[must_use]
pub fn acp_v1_mismatches(
    direction: Direction,
    message: &serde_json::Value,
    answering: Option<&str>,
) -> Vec<String> {
    schema::acp_v1().mismatches_of(direction, message, answering)
}

/// The schema of ACP `version`, compiled once.
fn acp_of(version: Version) -> &'static schema::Acp {
    match version {
        Version::V1 => schema::acp_v1(),
        Version::V2 => schema::acp_v2(),
    }
}

/// Who sends a request or a notification of `method` on an ACP `version` connection: a client
/// ([`Direction::ToDaemon`]) or the daemon. Read from the official schema's sides, then from
/// `ai.localix.schema.json` for a method of ours; `None` for a method neither names, or one both
/// sides send.
#[must_use]
pub fn sender(version: Version, method: &str) -> Option<Direction> {
    acp_of(version)
        .sender(method)
        .or_else(|| schema::contract().sender(method))
}

/// What does not match in a message that went `direction` on an ACP `version` connection: the
/// official schema of that version by its method's type, a method or `_meta` key of ours by
/// `ai.localix.schema.json`, and the `data` of an error code the contract names; `answering` is
/// the method of the request a response answers. What the documentation's examples are held to
/// (`tests/docs.rs`).
#[must_use]
pub fn message_mismatches(
    version: Version,
    direction: Direction,
    message: &serde_json::Value,
    answering: Option<&str>,
) -> Vec<String> {
    let mut found = acp_of(version).mismatches_of(direction, message, answering);
    found.extend(schema::contract().error_mismatches(message));
    found
}

/// What does not match the shape `$defs/<name>` of ACP `version`'s official schema; `None` when
/// it has no shape of that name.
#[must_use]
pub fn acp_shape_mismatches(
    version: Version,
    name: &str,
    value: &serde_json::Value,
) -> Option<Vec<String>> {
    acp_of(version).def_mismatches(name, value)
}

/// What does not match in `value` under `ai.localix.schema.json`'s shape `$defs/<name>`, or under
/// the `_meta` key `name` (`ai.localix/...`); `None` when the contract names neither.
#[must_use]
pub fn localix_shape_mismatches(name: &str, value: &serde_json::Value) -> Option<Vec<String>> {
    schema::contract().def_mismatches(name, value)
}
