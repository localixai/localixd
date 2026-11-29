//! What the file system adapter fails with, typed and carrying its cause (err-thiserror-lib,
//! err-source-chain). The kinds a client is told (`missing`, `not-a-folder`, `not-a-file`,
//! `exists`, `not-empty`, `conflict`, and `outside` for an entry moved into itself) are their own
//! variants, each with the path it is about, so the shell maps them without reading an
//! `io::Error`.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// A failure of a read, a listing or a watch of this machine's files.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Nothing is at the path.
    #[error("nothing is at {}", path.display())]
    Missing {
        /// The path.
        path: PathBuf,
    },
    /// A folder was needed and something else is there (or on the way to it).
    #[error("{} is not a folder", path.display())]
    NotAFolder {
        /// The path.
        path: PathBuf,
    },
    /// A file was needed and something else is there.
    #[error("{} is not a file", path.display())]
    NotAFile {
        /// The path.
        path: PathBuf,
    },
    /// Something is at the path already (a folder made, an entry moved there).
    #[error("something is at {} already", path.display())]
    Exists {
        /// The path.
        path: PathBuf,
    },
    /// A folder with something in it, deleted without `recursive`.
    #[error("{} is not empty", path.display())]
    NotEmpty {
        /// The folder.
        path: PathBuf,
    },
    /// An entry moved into itself: the path it was to go to is under it.
    #[error("{} is under the entry moved there", path.display())]
    IntoItself {
        /// Where it was to go.
        path: PathBuf,
    },
    /// A write named a version of the file that is not the one there now (or none, and one is).
    #[error("{} is not the version the write replaces", path.display())]
    Conflict {
        /// The file.
        path: PathBuf,
    },
    /// The read did not answer by its deadline: the path is taken as unreadable. Its thread may
    /// still be stuck on it.
    #[error("the read did not answer within {0:?}")]
    Late(Duration),
    /// The read's thread stopped before it answered (it panicked, or the runtime is closing).
    #[error("the read stopped before it answered")]
    Stopped(#[source] tokio::task::JoinError),
    /// The machine refused or failed the call.
    #[error("cannot {op} {}", path.display())]
    Io {
        /// What was asked (`read`, `list`, `open`).
        op: &'static str,
        /// The path.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// The machine's watch could not be opened.
    #[error("cannot watch {}", path.display())]
    Watch {
        /// The folder.
        path: PathBuf,
        /// Why.
        #[source]
        source: notify::Error,
    },
}

impl Error {
    /// `source`, met while doing `op` to `path`, as the kind it means.
    pub(crate) fn io(op: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        move |source| {
            let kind = source.kind();
            let path = path.to_path_buf();
            if kind == std::io::ErrorKind::NotFound {
                Self::Missing { path }
            } else if kind == std::io::ErrorKind::NotADirectory {
                Self::NotAFolder { path }
            } else {
                Self::Io { op, path, source }
            }
        }
    }
}
