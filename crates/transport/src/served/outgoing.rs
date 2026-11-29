//! The outgoing way of a served WebSocket: each line one text frame, and its close `4403 this
//! device was revoked` once the connection was told it is revoked, else a plain close.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::Sink;
use futures::stream::SplitSink;
use tokio::sync::oneshot;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use crate::socket::ws_error;

/// The close of a connection whose device was revoked or expired while it was open.
pub const REVOKED_CLOSE: u16 = 4403;
/// What that close says.
const REVOKED_REASON: &str = "this device was revoked";

/// Lines out, as text frames.
pub(super) struct Outgoing<S> {
    sink: SplitSink<WebSocketStream<S>, Message>,
    revoked: Option<oneshot::Receiver<()>>,
    /// Whether it was told it is revoked.
    revoking: bool,
    /// Whether the revocation's close frame was handed to the socket already.
    told: bool,
}

impl<S> Outgoing<S> {
    pub(super) const fn new(
        sink: SplitSink<WebSocketStream<S>, Message>,
        revoked: Option<oneshot::Receiver<()>>,
    ) -> Self {
        Self {
            sink,
            revoked,
            revoking: false,
            told: false,
        }
    }
}

impl<S> Sink<String> for Outgoing<S>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    type Error = io::Error;

    fn poll_ready(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.sink)
            .poll_ready(context)
            .map_err(ws_error)
    }

    fn start_send(mut self: Pin<&mut Self>, line: String) -> io::Result<()> {
        Pin::new(&mut self.sink)
            .start_send(Message::text(line))
            .map_err(ws_error)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.sink)
            .poll_flush(context)
            .map_err(ws_error)
    }

    fn poll_close(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self
            .revoked
            .as_mut()
            .is_some_and(|revoked| revoked.try_recv().is_ok())
        {
            self.revoking = true;
            self.revoked = None;
        }
        if self.revoking && !self.told {
            match Pin::new(&mut self.sink).poll_ready(context) {
                Poll::Ready(Ok(())) => {}
                Poll::Ready(Err(error)) => return Poll::Ready(Err(ws_error(error))),
                Poll::Pending => return Poll::Pending,
            }
            let frame = CloseFrame {
                code: CloseCode::from(REVOKED_CLOSE),
                reason: REVOKED_REASON.into(),
            };
            Pin::new(&mut self.sink)
                .start_send(Message::Close(Some(frame)))
                .map_err(ws_error)?;
            self.told = true;
        }
        Pin::new(&mut self.sink)
            .poll_close(context)
            .map_err(ws_error)
    }
}
