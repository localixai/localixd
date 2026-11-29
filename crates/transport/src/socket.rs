//! The Unix socket: its folder private, a file left by a
//! daemon that is gone removed, the socket 0600 so holding it is being the device `local`, and
//! every connection's request read and upgraded by `served` (`/acp`, ACP over WebSocket). A claim
//! is one step under the lock of the pid file beside it (`holder`), which names who holds it.

use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use futures::{SinkExt as _, StreamExt as _, future};
use tokio::net::{UnixListener, UnixStream};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::TransportError;
use crate::lines::Lines;

mod holder;

/// The longest socket path the kernel takes (macOS's `sun_path`, the shorter of the two).
const MOST_PATH_BYTES: usize = 103;

/// The daemon that holds a socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holder {
    /// Its process id, as its claim wrote it; none when the file holds no number.
    pub pid: Option<u32>,
}

/// The daemon's socket, removed when dropped.
#[derive(Debug)]
pub struct Socket {
    listener: UnixListener,
    path: PathBuf,
}

impl Socket {
    /// Whether a socket may be made at `path`: the kernel takes paths this long.
    #[must_use]
    pub fn fits(path: &Path) -> bool {
        path.as_os_str().len() <= MOST_PATH_BYTES
    }

    /// Binds `path`: its folder made private (0700), a stale socket removed, the socket 0600, this
    /// process's pid in the file beside it; all under that file's lock, so of two claims at once
    /// one binds and the other finds it running.
    ///
    /// # Errors
    /// [`TransportError`] when the path is too long, something else is there, another daemon
    /// answers on it ([`TransportError::Running`], with its pid), or the system refuses.
    pub async fn claim(path: &Path) -> Result<Self, TransportError> {
        let failed = |source| TransportError::Io {
            path: path.to_owned(),
            source,
        };
        if !Self::fits(path) {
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
        let mut held = holder::Held::take(path)
            .await
            .map_err(|source| TransportError::Io {
                path: holder::pid_path(path),
                source,
            })?;
        match tokio::fs::symlink_metadata(path).await {
            Ok(found) if !found.file_type().is_socket_like() => {
                return Err(TransportError::NotASocket(path.to_owned()));
            }
            Ok(_) => {
                if UnixStream::connect(path).await.is_ok() {
                    let pid = held.pid();
                    return Err(TransportError::Running {
                        path: path.to_owned(),
                        pid,
                    });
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
        held.write_own().map_err(|source| TransportError::Io {
            path: holder::pid_path(path),
            source,
        })?;
        Ok(Self {
            listener,
            path: path.to_owned(),
        })
    }

    /// Who holds the socket at `path`: `Some` with the pid its claim wrote when a daemon answers
    /// on it, `None` when none does. Read under the claim's lock, so never mid-claim.
    ///
    /// # Errors
    /// [`TransportError::Io`] when the pid file cannot be opened or locked.
    pub async fn holder(path: &Path) -> Result<Option<Holder>, TransportError> {
        let held = holder::Held::existing(path)
            .await
            .map_err(|source| TransportError::Io {
                path: holder::pid_path(path),
                source,
            })?;
        let Some(mut held) = held else {
            return Ok(None);
        };
        if UnixStream::connect(path).await.is_err() {
            return Ok(None);
        }
        Ok(Some(Holder { pid: held.pid() }))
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
        Ok(client_lines(socket))
    }
}

/// A client's WebSocket text frames as lines. The daemon's close frame is the end of what comes:
/// a daemon that ends on purpose closes its connections so, and its process may be gone before
/// the answer to its close could be written. A connection that ends without one (the daemon
/// killed) is an error.
fn client_lines(socket: tokio_tungstenite::WebSocketStream<UnixStream>) -> Lines {
    let (sink, stream) = socket.split();
    let outgoing = sink
        .with(|line: String| future::ready(Ok::<_, tungstenite::Error>(Message::text(line))))
        .sink_map_err(ws_error);
    let incoming = stream
        .take_while(|message| future::ready(!matches!(message, Ok(Message::Close(_)))))
        .filter_map(|message| future::ready(line_of(message)));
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
