//! The ACP SDK's seam, layer 2 (AGENTS.md R3): the only crate that depends on the SDK's
//! connection machinery (`agent-client-protocol`, by revision of its main). It serves a client's
//! connection as the SDK's agent and drives a harness's as its client, both raw (the SDK's
//! `Builder::new`: no version guard) over [`Lines`]: one JSON message per line or WebSocket text
//! frame, whatever carries it (`localixd-transport`). Which ACP version a connection speaks is the
//! shell's to negotiate and translate (`crates/localixd/src/versions.rs`, D3): the frames here are
//! as the wire carried them. What a request means is the core's; this crate turns what the SDK
//! hands its handlers into
//! [`Inbound`] frames for the shell, and the core's frames ([`ToClient`], [`ToHarness`]) into SDK
//! calls. The envelope stays here: the SDK's request ids, its responders and cancellation.
//!
//! One connection is one task of the SDK's and an [`Outbox`]: everything the shell sends a
//! connection, and every responder the SDK hands over, goes through that one bounded channel, so
//! a responder is always kept before the core's answer to it is taken (one order, no lock, P2).

mod client;
mod harness;
mod ids;
mod outbox;
mod owed;

pub use agent_client_protocol::Lines;
pub use client::serve_client;
pub use harness::drive_harness;
pub use localixd_contracts::frame::{Inbound, ToClient, ToHarness};
pub use outbox::{Gone, Inbox, OUTBOX, Outbox, outbox};

use std::future::Future;

/// Where a connection's frames go: the shell's mailbox, tagged with the connection's number.
pub trait Deliver: Clone + Send + Sync + 'static {
    /// Hands one frame over, waiting while the mailbox is full (S6); `false` when the shell is
    /// gone and the connection is to end.
    fn deliver(&self, frame: Inbound) -> impl Future<Output = bool> + Send;
}

/// Why a connection ended other than by closing.
#[derive(Debug, thiserror::Error)]
pub enum AcpError {
    /// The SDK ended the connection with this error.
    #[error("the ACP connection failed: {0}")]
    Connection(#[source] agent_client_protocol::Error),
}
