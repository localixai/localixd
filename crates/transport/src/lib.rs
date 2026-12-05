//! The daemon's wire, layer 2 (AGENTS.md R3): one wire, ACP over WebSocket, one text frame per
//! message, on the Unix socket (0600, the device `local`),
//! the TCP port (a device's token or a browser's ticket) and the link out (`wss://`); and
//! ACP on stdio, newline-delimited, for `localixd acp`. Each is lines in, lines out, bounded (32
//! MiB a message from a client, S6): [`Lines`] is what the ACP SDK's `Lines` is made of, so the
//! shell hands it to `localixd-acp` as it comes.
//!
//! The modules: stdio, a child's pipes (a harness), the Unix socket (`socket`), the link out
//! (`wss`: the link's socket and its streams, the 4 MiB held toward a peer) and the TCP port
//! (`tcp`, each connection with its peer's address). Both listeners read each request with `served`, whose head the caller's gate decides
//! by (a token, a ticket, an origin).

mod error;
mod lines;
mod served;
mod socket;
mod tcp;
mod wss;

pub use error::{Pid, TransportError};
pub use lines::{LineSink, LineStream, Lines, over, stdio};
pub use served::outgoing::REVOKED_CLOSE;
pub use served::{Head, Request, Response, read_request};
pub use socket::{Holder, Socket};
pub use tcp::Tcp;
pub use wss::{
    ControlEvent, ControlSocket, DialError, DialTo, Gone, MOST_BUFFERED, StreamEnd, StreamFrames,
    StreamSender, StreamSocket, dial_control, dial_stream,
};

/// The most a client may send in one message (S6): a longer one ends its connection.
pub const CLIENT_MESSAGE_BYTES: usize = 32 * 1024 * 1024;

/// The most a harness may send in one message: a whole replay's update can be large, so the
/// bound is the client's twice; a longer one ends the harness's connection.
pub const HARNESS_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
