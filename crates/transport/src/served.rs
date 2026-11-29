//! One request to a listener of the daemon's: its head read, bounded, before anything is decided, then either answered in plain text
//! (a refusal, a ticket) or upgraded to the one wire, ACP over WebSocket, one text frame per
//! message. Who may connect is the caller's to decide from the head ([`Head`]): this module
//! reads and writes HTTP and nothing else. A connection closed for its device's revocation closes
//! `4403` ([`Request::upgrade`]'s `revoked`).

mod head;
pub(crate) mod outgoing;

pub use head::Head;

use std::fmt::Write as _;

use futures::{StreamExt as _, future};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::oneshot;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};

use crate::TransportError;
use crate::lines::Lines;
use crate::socket::line_of;
use head::parse_head;

/// The most a request's head may hold, its line and headers (S6); a longer one is refused.
const MOST_HEAD_BYTES: usize = 16 * 1024;

/// A plain answer: its status, headers and body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// The status.
    pub status: u16,
    /// Its headers beyond the length and `connection: close`.
    pub headers: Vec<(String, String)>,
    /// Its body.
    pub body: String,
}

impl Response {
    /// A `text/plain` answer: a refusal's sentence or a ticket.
    #[must_use]
    pub fn text(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: vec![("content-type".to_owned(), "text/plain".to_owned())],
            body: body.to_owned(),
        }
    }

    /// An `application/json` answer.
    #[must_use]
    pub fn json(status: u16, body: String) -> Self {
        Self {
            status,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body,
        }
    }

    /// No body.
    #[must_use]
    pub const fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: String::new(),
        }
    }

    /// The same answer with one more header.
    #[must_use]
    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

const fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        426 => "Upgrade Required",
        431 => "Request Header Fields Too Large",
        _ => "Status",
    }
}

/// An accepted connection whose request's head was read.
#[derive(Debug)]
pub struct Request<S> {
    stream: S,
    head: Head,
    /// What was read past the head (a client that did not wait for the answer).
    rest: Vec<u8>,
}

/// Reads one request's head from `stream`, at most [`MOST_HEAD_BYTES`]; a head too long or not
/// HTTP is answered `431` or `400` and refused.
///
/// # Errors
/// [`TransportError::Request`] when it is not a request, [`TransportError::Answer`] when the
/// connection fails.
pub async fn read_request<S>(mut stream: S) -> Result<Request<S>, TransportError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut read = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    let end = loop {
        if let Some(at) = read.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        if read.len() > MOST_HEAD_BYTES {
            answer(
                &mut stream,
                &Response::text(431, "request header too large"),
            )
            .await?;
            return Err(TransportError::Request("a head past its bound".to_owned()));
        }
        let got = stream
            .read(&mut chunk)
            .await
            .map_err(TransportError::Answer)?;
        if got == 0 {
            return Err(TransportError::Request(
                "closed before its head ended".to_owned(),
            ));
        }
        read.extend_from_slice(chunk.get(..got).unwrap_or_default());
    };
    let text = String::from_utf8_lossy(read.get(..end).unwrap_or_default()).into_owned();
    let Some(head) = parse_head(&text) else {
        answer(&mut stream, &Response::text(400, "bad request")).await?;
        return Err(TransportError::Request("not an HTTP request".to_owned()));
    };
    let rest = read.get(end + 4..).unwrap_or_default().to_vec();
    Ok(Request { stream, head, rest })
}

async fn answer<S: AsyncWrite + Unpin>(
    stream: &mut S,
    response: &Response,
) -> Result<(), TransportError> {
    let mut text = format!(
        "HTTP/1.1 {} {}\r\n",
        response.status,
        reason(response.status)
    );
    for (name, value) in &response.headers {
        let _written = write!(text, "{name}: {value}\r\n");
    }
    let _written = write!(
        text,
        "content-length: {}\r\nconnection: close\r\n\r\n{}",
        response.body.len(),
        response.body
    );
    stream
        .write_all(text.as_bytes())
        .await
        .map_err(TransportError::Answer)?;
    stream.shutdown().await.map_err(TransportError::Answer)
}

impl<S> Request<S>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    /// What it asked.
    #[must_use]
    pub const fn head(&self) -> &Head {
        &self.head
    }

    /// Answers it and closes the connection.
    ///
    /// # Errors
    /// [`TransportError::Answer`] when the connection fails.
    pub async fn respond(mut self, response: &Response) -> Result<(), TransportError> {
        answer(&mut self.stream, response).await
    }

    /// Upgrades it to a WebSocket whose text frames, each at most `most` bytes, are its lines,
    /// with `headers` on the `101`. A frame past the bound or a binary one ends it. Once
    /// `revoked` is told, the connection's close is `4403 this device was revoked`.
    ///
    /// # Errors
    /// [`TransportError::Answer`] when the `101` cannot be written; [`TransportError::Request`]
    /// for a request that is no WebSocket upgrade (answer it `426` first).
    pub async fn upgrade(
        mut self,
        most: usize,
        headers: &[(&str, &str)],
        revoked: Option<oneshot::Receiver<()>>,
    ) -> Result<Lines, TransportError> {
        let key = self
            .head
            .header("sec-websocket-key")
            .ok_or_else(|| TransportError::Request("no WebSocket key".to_owned()))?;
        let mut text = format!(
            "HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\n\
             sec-websocket-accept: {}\r\n",
            derive_accept_key(key.as_bytes())
        );
        for (name, value) in headers {
            let _written = write!(text, "{name}: {value}\r\n");
        }
        text.push_str("\r\n");
        self.stream
            .write_all(text.as_bytes())
            .await
            .map_err(TransportError::Answer)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(most))
            .max_frame_size(Some(most));
        let socket = WebSocketStream::from_partially_read(
            self.stream,
            self.rest,
            Role::Server,
            Some(config),
        )
        .await;
        let (sink, stream) = socket.split();
        let incoming = stream.filter_map(|message| future::ready(line_of(message)));
        Ok((
            Box::pin(outgoing::Outgoing::new(sink, revoked)),
            Box::pin(incoming),
        ))
    }
}
