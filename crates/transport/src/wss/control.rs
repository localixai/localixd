//! The link itself: the service's text frames (requests to open a stream), and every frame
//! heard as a sign the link is alive, until it ends, told once in fixed words. The service's pings are answered by tungstenite as they are read.

use futures::StreamExt as _;
use tokio_tungstenite::tungstenite::error::ProtocolError;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{Error, Message};

use super::Socket;

/// What the link heard next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlEvent {
    /// A text frame from the service.
    Text(String),
    /// A ping, a pong or a binary frame: nothing to act on, but the link is alive.
    Heard,
    /// The link ended: `closed (<code>)` for a close frame (1005 when it carried none), `closed
    /// (1006)` for a connection that ended without one, `the socket failed` for an error.
    Ended(String),
}

/// The link's socket, read by one task.
#[derive(Debug)]
pub struct ControlSocket {
    socket: Socket,
    ended: Option<String>,
}

impl ControlSocket {
    pub(super) const fn new(socket: Socket) -> Self {
        Self {
            socket,
            ended: None,
        }
    }

    /// The next thing the link heard; once it ended, that end again on every call. Cancel-safe:
    /// a frame half read stays in tungstenite's buffer for the next call.
    pub async fn next(&mut self) -> ControlEvent {
        if let Some(ended) = &self.ended {
            return ControlEvent::Ended(ended.clone());
        }
        let event = match self.socket.next().await {
            Some(Ok(Message::Text(text))) => ControlEvent::Text(text.as_str().to_owned()),
            Some(Ok(
                Message::Ping(_) | Message::Pong(_) | Message::Binary(_) | Message::Frame(_),
            )) => ControlEvent::Heard,
            Some(Ok(Message::Close(frame))) => {
                let code = frame.map_or(CloseCode::Status, |frame| frame.code);
                ControlEvent::Ended(format!("closed ({})", u16::from(code)))
            }
            Some(Err(error)) => ControlEvent::Ended(ended_by(&error).to_owned()),
            None => ControlEvent::Ended(ABNORMAL.to_owned()),
        };
        if let ControlEvent::Ended(reason) = &event {
            self.ended = Some(reason.clone());
        }
        event
    }

    /// Drops the connection at once: no close handshake, which would wait on an end that may be
    /// silent.
    pub fn terminate(self) {
        drop(self.socket);
    }
}

/// A connection that ended without a close frame, as a WebSocket says it.
const ABNORMAL: &str = "closed (1006)";

/// How a read error ends the link: the connection ending without a close frame is 1006, as a
/// WebSocket reports it; anything else is a failed socket.
pub(super) fn ended_by(error: &Error) -> &'static str {
    let fin = matches!(
        error,
        Error::Protocol(ProtocolError::ResetWithoutClosingHandshake)
            | Error::ConnectionClosed
            | Error::AlreadyClosed
    ) || matches!(error, Error::Io(io) if io.kind() == std::io::ErrorKind::UnexpectedEof);
    if fin { ABNORMAL } else { "the socket failed" }
}
