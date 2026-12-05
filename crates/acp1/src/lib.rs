//! ACP v1 spoken to a v1 client or harness over the core's v2 frames (D3), sans IO (P1): one
//! translator per connection, [`ClientV1`] in front of the core for a v1 client and
//! [`HarnessV1`] behind it for a harness that answered v1. The core keeps one model, v2; the
//! translator is the narrow adapter the ACP v2 migration guide asks for ("Supporting v1 and v2
//! side by side": general struct conversions cannot do the lifecycle differences, so an adapter
//! reports what it cannot map). Every shape is taken from the vendored schemas
//! (`crates/contracts/schema/acp-sdk/v1.schema.json`, `schema.unstable.json`), the schema crate
//! the workspace pins (`agent-client-protocol-schema` 1.22.0, modules `v1` and `v2`) and the
//! official docs, cited beside each mapping.
//!
//! Every input gives a [`Step`], never a panic (P4). A v1 party is never sent a message its
//! schema rejects; a request the other version cannot say is answered by the translator
//! (`-32601`, `-32602`), and a notification it cannot say is dropped with a [`Loss`] for the log.
//! Every map it keeps is bounded (S6); ids it makes are counters (P1). Our `_ai.localix/*`
//! methods and notifications pass unchanged both ways: their payloads are our own contract and
//! stay v2-shaped.

mod asks;
mod bound;
mod caps;
mod client;
mod client_out;
mod config;
mod content;
mod harness;
mod harness_in;
mod ids;
mod init;
mod json;
mod ours;
mod plans;
mod session;
mod step;
mod tools;
mod updates_down;
mod updates_up;

#[cfg(test)]
mod tests;

pub use client::ClientV1;
pub use harness::{HarnessV1, Unsayable};
pub use step::{Loss, Reason, Step};

use serde_json::Value;

/// An ACP version the daemon speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    /// Stable ACP v1, through this translator.
    V1,
    /// ACP v2, the core's own.
    V2,
}

/// The daemon's v2 `initialize` for a harness as it goes out, readable by a v1 harness too: v2's
/// client capabilities and, beside them, v1's markers for what a harness gates its answer on
/// (`auth.terminal`).
///
/// # Errors
/// When the request does not serialize (a bug of ours).
pub fn harness_initialize(
    request: &localixd_contracts::acp::InitializeRequest,
) -> Result<Value, serde_json::Error> {
    init::harness_request(request)
}

/// The version a harness picked in its answer to the daemon's v2 `initialize`
/// (`result.protocolVersion`): `Some(Version::V2)`, `Some(Version::V1)`, or `None` for any other.
#[must_use]
pub fn harness_version(result: &Value) -> Option<Version> {
    match result.get("protocolVersion").and_then(Value::as_u64) {
        Some(1) => Some(Version::V1),
        Some(2) => Some(Version::V2),
        Some(_) | None => None,
    }
}
