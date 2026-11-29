//! Why a transport could not be opened.

use std::path::PathBuf;

/// A transport that could not be opened or upgraded.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    /// The socket's path is longer than the kernel takes (`sun_path`).
    #[error("{} is longer than a socket path may be ({most} bytes)", path.display())]
    PathTooLong {
        /// The path.
        path: PathBuf,
        /// The most the kernel takes.
        most: usize,
    },
    /// Something other than a socket is at the path.
    #[error("{} exists and is not a socket; move it away", .0.display())]
    NotASocket(PathBuf),
    /// Another daemon answers on the socket.
    #[error("localixd is already running on {} ({})", path.display(), Pid(*pid))]
    Running {
        /// The socket.
        path: PathBuf,
        /// The pid its claim wrote; none when it cannot be read.
        pid: Option<u32>,
    },
    /// The socket or its folder could not be made.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: std::io::Error,
    },
    /// The TCP port could not be listened on.
    #[error("{address}: {source}")]
    Bind {
        /// The address.
        address: String,
        /// What the system said.
        #[source]
        source: std::io::Error,
    },
    /// What a connection sent is not a request the listener reads.
    #[error("{0}")]
    Request(String),
    /// A connection failed while it was answered.
    #[error("the connection failed: {0}")]
    Answer(#[source] std::io::Error),
    /// A connection's WebSocket upgrade failed.
    #[error("the WebSocket upgrade failed: {0}")]
    Upgrade(#[source] tokio_tungstenite::tungstenite::Error),
}

/// A pid as a person reads it: `pid 123`, or `pid unknown`.
#[derive(Debug, Clone, Copy)]
pub struct Pid(pub Option<u32>);

impl std::fmt::Display for Pid {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Some(pid) => write!(formatter, "pid {pid}"),
            None => formatter.write_str("pid unknown"),
        }
    }
}
