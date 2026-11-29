//! The link out to the service: a WebSocket over TLS (`wss://`), or plain `ws://` to this
//! machine only (a test's service, a relay of one's own), with `Authorization: Bearer` and the
//! machine report's headers on the upgrade. Two kinds of socket come of a dial: the link itself
//! ([`ControlSocket`]: text frames, and every frame heard as liveness) and a stream the service
//! asked for ([`StreamSocket`]: binary frames only, each bounded, at most 4 MiB held toward a slow
//! peer).
//!
//! No timer is armed here (E5): the dial's deadline and the link's silence are the pure link
//! machine's due moments, and the shell aborts a dial task or terminates a socket when one passes.
//!
//! TLS is rustls over ring with the system's own verifier ([`tls`]), the same rustls and
//! verifier the HTTPS adapter's ureq links, so the binary holds one TLS stack and one source of
//! trust.

mod control;
mod stream;
mod tls;

pub use control::{ControlEvent, ControlSocket};
pub use stream::{Gone, MOST_BUFFERED, StreamEnd, StreamFrames, StreamSender, StreamSocket};

use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::{HeaderName, HeaderValue, Uri};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Error};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

/// A dialled socket, before it is a link or a stream.
type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Where to dial and with what.
#[derive(Debug, Clone, Copy)]
pub struct DialTo<'a> {
    /// `wss://…`, or `ws://` to this machine.
    pub url: &'a str,
    /// The link's credential, sent as `Authorization: Bearer <bearer>`.
    pub bearer: &'a str,
    /// More headers for the upgrade (the machine report), each name in lowercase.
    pub headers: &'a [(&'static str, String)],
    /// The most one incoming message may hold, in bytes (S6).
    pub most: usize,
}

/// Why a dial did not give a socket.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DialError {
    /// The service answered the upgrade with this HTTP status instead of 101.
    #[error("the service answered {status}")]
    Refused {
        /// The status.
        status: u16,
    },
    /// The address, the connection, TLS or the upgrade failed: what the system or TLS said.
    #[error("{0}")]
    Failed(String),
}

/// Dials the link itself.
///
/// # Errors
/// [`DialError::Refused`] with the status of a refused upgrade; [`DialError::Failed`] for an
/// address that may not be dialled (`ws://` to another machine), a failed connection or TLS.
pub async fn dial_control(to: DialTo<'_>) -> Result<ControlSocket, DialError> {
    Box::pin(dial(&to)).await.map(ControlSocket::new)
}

/// Dials a stream the service asked for, or the spare, and starts its one task.
///
/// # Errors
/// As [`dial_control`].
pub async fn dial_stream(to: DialTo<'_>) -> Result<StreamSocket, DialError> {
    let socket = Box::pin(dial(&to)).await?;
    Ok(StreamSocket::new(socket))
}

async fn dial(to: &DialTo<'_>) -> Result<Socket, DialError> {
    let failed = |said: &dyn std::fmt::Display| DialError::Failed(format!("{}: {said}", to.url));
    let uri: Uri = to
        .url
        .parse()
        .map_err(|error: tungstenite::http::uri::InvalidUri| failed(&error))?;
    let host = uri.host().ok_or_else(|| failed(&"no host"))?;
    let (secure, port) = match uri.scheme_str() {
        Some("wss") => (true, uri.port_u16().unwrap_or(443)),
        Some("ws") if tls::loopback(host) => (false, uri.port_u16().unwrap_or(80)),
        Some(_) | None => return Err(failed(&"only wss://, or ws:// to this machine, is dialled")),
    };
    let mut request = to
        .url
        .into_client_request()
        .map_err(|error| failed(&error))?;
    let headers = request.headers_mut();
    let bearer = HeaderValue::try_from(format!("Bearer {}", to.bearer))
        .map_err(|_bad| failed(&"the credential is not a header's value"))?;
    headers.insert(tungstenite::http::header::AUTHORIZATION, bearer);
    for (name, value) in to.headers {
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|error| failed(&error))?;
        let value = HeaderValue::try_from(value.as_str()).map_err(|error| failed(&error))?;
        headers.insert(name, value);
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let tcp = TcpStream::connect((bare, port))
        .await
        .map_err(|error| failed(&error))?;
    // Frames go out as they are sent: nothing waits in a buffer of ours for more to come.
    let _nodelay = tcp.set_nodelay(true);
    let connector = if secure {
        Connector::Rustls(tls::client_config().map_err(|error| failed(&error))?)
    } else {
        Connector::Plain
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(to.most))
        .max_frame_size(Some(to.most));
    let (socket, _answer) = tokio_tungstenite::client_async_tls_with_config(
        request,
        tcp,
        Some(config),
        Some(connector),
    )
    .await
    .map_err(|error| {
        if let Error::Http(answer) = &error {
            DialError::Refused {
                status: answer.status().as_u16(),
            }
        } else {
            failed(&error)
        }
    })?;
    Ok(socket)
}
