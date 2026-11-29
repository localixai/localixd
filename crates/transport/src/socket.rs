//! The Unix socket: its folder private, a file left by a
//! daemon that is gone removed, the socket 0600 so holding it is being the device `local`, and
//! every connection's request read and upgraded by `served` (`/acp`, ACP over WebSocket).

use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use futures::{SinkExt as _, StreamExt as _, future};
use tokio::net::{UnixListener, UnixStream};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::TransportError;
use crate::lines::Lines;

/// The longest socket path the kernel takes (macOS's `sun_path`, the shorter of the two).
const MOST_PATH_BYTES: usize = 103;

/// The daemon's socket, removed when dropped.
#[derive(Debug)]
pub struct Socket {
    listener: UnixListener,
    path: PathBuf,
}

impl Socket {
    /// Binds `path`: its folder made private (0700), a stale socket removed, the socket 0600.
    ///
    /// # Errors
    /// [`TransportError`] when the path is too long, something else is there, another daemon
    /// answers on it, or the system refuses.
    pub async fn claim(path: &Path) -> Result<Self, TransportError> {
        let failed = |source| TransportError::Io {
            path: path.to_owned(),
            source,
        };
        if path.as_os_str().len() > MOST_PATH_BYTES {
            return Err(TransportError::PathTooLong {
                path: path.to_owned(),
                most: MOST_PATH_BYTES,
            });
        }
        if let Some(folder) = path.parent() {
            tokio::fs::create_dir_all(folder).await.map_err(failed)?;
            let private = std::fs::Permissions::from_mode(0o700);
            tokio::fs::set_permissions(folder, private)
                .await
                .map_err(failed)?;
        }
        match tokio::fs::symlink_metadata(path).await {
            Ok(found) if !found.file_type().is_socket_like() => {
                return Err(TransportError::NotASocket(path.to_owned()));
            }
            Ok(_) => {
                if UnixStream::connect(path).await.is_ok() {
                    return Err(TransportError::Running(path.to_owned()));
                }
                tokio::fs::remove_file(path).await.map_err(failed)?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(failed(error)),
        }
        let listener = UnixListener::bind(path).map_err(failed)?;
        let own = std::fs::Permissions::from_mode(0o600);
        tokio::fs::set_permissions(path, own)
            .await
            .map_err(failed)?;
        Ok(Self {
            listener,
            path: path.to_owned(),
        })
    }

    /// Where it listens.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The next connection, its request not read yet (`served::read_request`), so one slow
    /// handshake never holds the next accept.
    ///
    /// # Errors
    /// What the system said of the accept.
    pub async fn accept(&self) -> io::Result<UnixStream> {
        self.listener.accept().await.map(|(stream, _)| stream)
    }

    /// Connects to the daemon listening on `path` as a client (`localixd acp` through a running
    /// `serve`, and tests), its text frames each at most `most` bytes.
    ///
    /// # Errors
    /// [`TransportError::Io`] when nothing listens; [`TransportError::Upgrade`] when the
    /// handshake fails.
    pub async fn connect(path: &Path, most: usize) -> Result<Lines, TransportError> {
        let stream = UnixStream::connect(path)
            .await
            .map_err(|source| TransportError::Io {
                path: path.to_owned(),
                source,
            })?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(most))
            .max_frame_size(Some(most));
        let (socket, _answer) =
            tokio_tungstenite::client_async_with_config("ws://localhost/acp", stream, Some(config))
                .await
                .map_err(TransportError::Upgrade)?;
        Ok(lines_of(socket))
    }
}

/// A WebSocket's text frames as lines.
fn lines_of(socket: tokio_tungstenite::WebSocketStream<UnixStream>) -> Lines {
    let (sink, stream) = socket.split();
    let outgoing = sink
        .with(|line: String| future::ready(Ok::<_, tungstenite::Error>(Message::text(line))))
        .sink_map_err(ws_error);
    let incoming = stream.filter_map(|message| future::ready(line_of(message)));
    (Box::pin(outgoing), Box::pin(incoming))
}

impl Drop for Socket {
    fn drop(&mut self) {
        // The next daemon removes a socket left behind as well, so a failure here only leaves a
        // file that `claim` takes care of.
        drop(std::fs::remove_file(&self.path));
    }
}

/// A frame as a line: text is one, control frames are none, anything else ends the connection.
pub(crate) fn line_of(message: Result<Message, tungstenite::Error>) -> Option<io::Result<String>> {
    match message {
        Ok(Message::Text(text)) => Some(Ok(text.as_str().to_owned())),
        Ok(Message::Binary(_)) => Some(Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a binary frame on the socket: ACP is text",
        ))),
        Ok(Message::Ping(_) | Message::Pong(_) | Message::Close(_) | Message::Frame(_)) => None,
        Err(error) => Some(Err(ws_error(error))),
    }
}

/// A WebSocket error as the line streams say errors: the system's own when it is one.
pub(crate) fn ws_error(error: tungstenite::Error) -> io::Error {
    if let tungstenite::Error::Io(error) = error {
        error
    } else {
        io::Error::other(error)
    }
}

/// Whether a file type is a socket, said without naming the platform's extension trait twice.
trait SocketLike {
    fn is_socket_like(&self) -> bool;
}

impl SocketLike for std::fs::FileType {
    fn is_socket_like(&self) -> bool {
        std::os::unix::fs::FileTypeExt::is_socket(self)
    }
}
