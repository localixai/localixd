//! A connection's one bounded channel: the shell's frames for it, the responders the SDK hands
//! over, the requests settled, and the shell's word to close, in the order they were sent.

use agent_client_protocol::{RawJsonRpcId, Responder};
use localixd_contracts::frame::{AskId, ReqId};
use tokio::sync::{mpsc, oneshot};

use crate::owed::Kind;

/// How many messages a connection's outbox holds before its sender waits (S6).
pub const OUTBOX: usize = 256;

/// The connection is gone: what was sent to it is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the connection is gone")]
pub struct Gone;

/// What reaches a connection's task.
pub(crate) enum Msg<F> {
    /// A frame of the core's.
    Frame(F),
    /// The responder of a request the SDK just handed over, kept by the adapter's number (raw:
    /// the connection is version-neutral, its version the shell's), and what kind of request it answers.
    Keep(ReqId, Box<Responder<serde_json::Value>>, Kind),
    /// A request of the core's was answered.
    Settled(AskId),
    /// The core's number for the request the peer knows by this wire id, if one of the core's
    /// is still in flight under it (a harness's `elicitation/create` tied to a request, `ids`).
    Lookup(RawJsonRpcId, oneshot::Sender<Option<AskId>>),
    /// The shell closes the connection.
    Close,
}

/// The sending half of a connection's channel, cloned freely; `F` is the frame type of its
/// direction ([`ToClient`](crate::ToClient) or [`ToHarness`](crate::ToHarness)).
pub struct Outbox<F>(pub(crate) mpsc::Sender<Msg<F>>);

impl<F> Clone for Outbox<F> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<F> std::fmt::Debug for Outbox<F> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Outbox")
    }
}

impl<F> Outbox<F> {
    /// Sends the connection a frame, waiting while its channel is full.
    ///
    /// # Errors
    /// [`Gone`] when the connection has ended.
    pub async fn send(&self, frame: F) -> Result<(), Gone> {
        self.0.send(Msg::Frame(frame)).await.map_err(|_closed| Gone)
    }

    /// Closes the connection once what was sent before is out.
    ///
    /// # Errors
    /// [`Gone`] when it has ended already.
    pub async fn close(&self) -> Result<(), Gone> {
        self.0.send(Msg::Close).await.map_err(|_closed| Gone)
    }

    pub(crate) async fn keep(&self, msg: Msg<F>) -> bool {
        self.0.send(msg).await.is_ok()
    }
}

/// The receiving half, handed to [`serve_client`](crate::serve_client) or
/// [`drive_harness`](crate::drive_harness).
pub struct Inbox<F>(pub(crate) mpsc::Receiver<Msg<F>>);

impl<F> std::fmt::Debug for Inbox<F> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Inbox")
    }
}

/// A connection's channel, made before its task starts so the shell can send at once.
#[must_use]
pub fn outbox<F>() -> (Outbox<F>, Inbox<F>) {
    let (send, receive) = mpsc::channel(OUTBOX);
    (Outbox(send), Inbox(receive))
}
