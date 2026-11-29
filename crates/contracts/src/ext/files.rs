//! The files of a folder on this machine: a tree to list, a
//! file to read and write, and changes as they happen. A folder is named by `root`, an absolute
//! path to a folder that exists (S2), and every path in it is relative to that root,
//! `/`-separated, never leaving it.

use serde::{Deserialize, Serialize};

use crate::wire::{Count, Meta, NonNegative, SafeInt, nullable, present};

pub use super::paths::{EntryPath, RelativePath, Root};
pub use super::search::{
    FilesSearchParams, FilesSearchResult, MatchKind, SEARCH_FILES, SEARCH_LIMIT, SearchLimit,
    SearchMatch, SearchQuery,
};

/// The largest file a read sends whole: larger ones answer their size and hash only.
pub const FILE_READ_BYTES: u64 = 4 * 1024 * 1024;
/// How many entries a list answers at most; past it, `truncated`.
pub const LIST_ENTRIES: usize = 5000;
/// The code a write is refused with when the file changed since the version it names.
pub const FILE_CONFLICT: i32 = -32010;

/// What an entry of a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    /// A file.
    File,
    /// A folder.
    Dir,
    /// A symbolic link, never followed.
    Link,
    /// Anything else (a socket, a device).
    Other,
}

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FileEntry {
    /// Its name.
    pub name: String,
    /// What it is.
    pub kind: FileKind,
    /// Bytes, for a file.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub size: Option<Count>,
    /// Last modified, in milliseconds since the epoch.
    pub modified: NonNegative,
}

/// `_ai.localix/files/watch` and `/unwatch`'s params: a root and nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct InRoot {
    /// The folder.
    pub root: Root,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/files/list`'s params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FilesListParams {
    /// The folder.
    pub root: Root,
    /// The folder inside it to list; the root when not said.
    #[serde(default = "the_root")]
    pub path: RelativePath,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

fn the_root() -> RelativePath {
    RelativePath::root()
}

/// `_ai.localix/files/list`'s result: folders first, each by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FilesListResult {
    /// The entries, at most [`LIST_ENTRIES`].
    pub entries: Vec<FileEntry>,
    /// There were more.
    pub truncated: bool,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// A params shape naming one entry of a root: `files/read`, `/mkdir`, and `git/diff`'s path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct AtEntry {
    /// The folder.
    pub root: Root,
    /// The entry.
    pub path: EntryPath,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/files/read`'s result: text when it is text, nothing when binary or too large.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct FilesReadResult {
    /// Bytes.
    pub size: Count,
    /// Last modified, in milliseconds since the epoch.
    pub modified: NonNegative,
    /// SHA-256 of the whole file, hex: what a write names as the version it replaces.
    pub hash: String,
    /// Present when the file is UTF-8 text no larger than [`FILE_READ_BYTES`].
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub text: Option<String>,
    /// It is not text.
    pub binary: bool,
    /// Larger than the read's limit: no text is sent.
    pub too_large: bool,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/files/write`'s params: a file written whole, atomically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FilesWriteParams {
    /// The folder.
    pub root: Root,
    /// The file.
    pub path: EntryPath,
    /// Its new text.
    pub text: String,
    /// The hash it replaces; `null`: the file must not exist.
    #[serde(deserialize_with = "nullable")]
    pub base: Option<String>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/files/write`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FilesWriteResult {
    /// The new hash.
    pub hash: String,
    /// The new size.
    pub size: SafeInt,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/files/rename`'s params: never over something that exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FilesRenameParams {
    /// The folder.
    pub root: Root,
    /// The entry moved.
    pub from: EntryPath,
    /// Where to.
    pub to: EntryPath,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/files/delete`'s params: for good, there is no trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FilesDeleteParams {
    /// The folder.
    pub root: Root,
    /// The entry.
    pub path: EntryPath,
    /// A folder with anything in it needs it.
    #[serde(default)]
    pub recursive: bool,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// Why a files call was refused, in the error's `data` as `kind` beside `path`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FilesErrorKind {
    /// The path leaves the root.
    Outside,
    /// Nothing is there (ACP's resource not found).
    Missing,
    /// The file changed since the version named ([`FILE_CONFLICT`]).
    Conflict,
    /// A file was asked for and this is not one.
    NotAFile,
    /// A folder was asked for and this is not one.
    NotAFolder,
    /// Something is there already.
    Exists,
    /// A folder with something in it, deleted without `recursive`.
    NotEmpty,
}

/// `_ai.localix/files/changed`: what changed under a watched root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FilesChanged {
    /// The root.
    pub root: String,
    /// The folders whose entries or files changed (`""` the root), or `null` when too much
    /// changed to say: read again what is open.
    #[serde(deserialize_with = "nullable")]
    pub dirs: Option<Vec<String>>,
    /// Something under `.git` changed.
    pub git: bool,
    /// The daemon stopped watching the root (the least recently used goes first).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub dropped: Option<bool>,
}

crate::wire::objects!(
    FileEntry,
    InRoot,
    FilesListParams,
    FilesListResult,
    AtEntry,
    FilesReadResult,
    FilesWriteParams,
    FilesWriteResult,
    FilesRenameParams,
    FilesDeleteParams,
    FilesChanged,
);
