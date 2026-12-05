//! A call on a folder's files the core asks the shell to make: the root is a real path the core
//! read first (S2), every path is relative to it, and the shell keeps each inside it
//! (`localixd-files`'s `resolve_inside`). A list, a read and a search only read; a write, a folder
//! made, a rename and a delete change the folder, and the shell forgets its search listings after
//! each.

use localixd_contracts::ext::files::{
    EntryPath, FilesErrorKind, FilesListResult, FilesReadResult, FilesSearchResult,
    FilesWriteResult, RelativePath, SearchLimit, SearchQuery, WriteContent,
};

/// A files call: what to do in which folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesCall {
    /// The folder, by its real path.
    pub root: String,
    /// What to do in it.
    pub op: FilesOp,
}

/// What a files call does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesOp {
    /// One folder's entries, folders first (`_ai.localix/files/list`).
    List {
        /// The folder, `""` the root.
        path: RelativePath,
    },
    /// A file's size, time, hash and text (`_ai.localix/files/read`).
    Read {
        /// The file.
        path: EntryPath,
    },
    /// A file written whole and atomically, its mode kept (0644 for a new one), refused as
    /// `conflict` when it is not the version `base` names (`_ai.localix/files/write`). The core
    /// sends one write of a file at a time, so a check and its rename never interleave.
    Write {
        /// The file.
        path: EntryPath,
        /// Its new content: text, or any bytes (`data`).
        content: WriteContent,
        /// The SHA-256 of the version it replaces; `None`: it must not exist.
        base: Option<String>,
    },
    /// A folder and the folders above it (`_ai.localix/files/mkdir`).
    Mkdir {
        /// The folder.
        path: EntryPath,
    },
    /// An entry moved inside the root, never over one there (`_ai.localix/files/rename`).
    Rename {
        /// Where it is.
        from: EntryPath,
        /// Where it goes.
        to: EntryPath,
    },
    /// An entry deleted for good (`_ai.localix/files/delete`).
    Delete {
        /// The entry.
        path: EntryPath,
        /// Whether a folder goes with what is in it.
        recursive: bool,
    },
    /// Files and folders whose names match, best first (`_ai.localix/files/search`).
    Search {
        /// What to match.
        query: SearchQuery,
        /// How many to answer at most.
        limit: SearchLimit,
    },
}

impl FilesOp {
    /// Whether the call changes the folder (the shell's search listings are read again after).
    #[must_use]
    pub const fn changes(&self) -> bool {
        match self {
            Self::Write { .. } | Self::Mkdir { .. } | Self::Rename { .. } | Self::Delete { .. } => {
                true
            }
            Self::List { .. } | Self::Read { .. } | Self::Search { .. } => false,
        }
    }
}

/// What a files call did.
#[derive(Debug, Clone, PartialEq)]
pub enum FilesDone {
    /// A list's answer.
    Listed(FilesListResult),
    /// A read's answer.
    Read(Box<FilesReadResult>),
    /// A write's answer.
    Written(FilesWriteResult),
    /// A folder made, an entry moved or deleted: answered `{}`.
    Changed,
    /// A search's answer.
    Found(FilesSearchResult),
}

/// Why a files call did not do it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesFailure {
    /// Refused for a reason a client is told: `{ path, kind }`.
    Refused {
        /// Why.
        kind: FilesErrorKind,
        /// The path it is about, as the call named it.
        path: String,
    },
    /// The machine failed (a permission, a disk): the daemon's own error, its words for the
    /// log and for the answer's `details` (S7: never what the call carried).
    Failed(String),
}
