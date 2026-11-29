//! What a files call that did not do its work answers: a refusal a client is told, `{ kind, path }`
//! with the path relative to the root, or the machine's failure in the daemon's own words. Those
//! words never carry a path or anything else the call carried (S7): an `io::Error` from the
//! standard library says only what went wrong.

use std::path::Path;

use localixd_contracts::ext::files::FilesErrorKind;
use localixd_core::FilesFailure;
use localixd_files::paths::{Refused, relative};
use localixd_fs::Error;

/// A refusal of `kind` about `path`, relative to the root.
#[must_use]
pub fn refused(kind: FilesErrorKind, path: &str) -> FilesFailure {
    FilesFailure::Refused {
        kind,
        path: path.to_owned(),
    }
}

/// The refusal a client is told for `error`, which names an absolute path under `root`, said
/// relative to the root; the machine's failure for an error that is not a refusal.
#[must_use]
pub fn told(root: &Path, error: &Error) -> FilesFailure {
    let (kind, path) = match error {
        Error::Missing { path } => (FilesErrorKind::Missing, path),
        Error::NotAFolder { path } => (FilesErrorKind::NotAFolder, path),
        Error::NotAFile { path } => (FilesErrorKind::NotAFile, path),
        Error::Exists { path } => (FilesErrorKind::Exists, path),
        Error::NotEmpty { path } => (FilesErrorKind::NotEmpty, path),
        Error::IntoItself { path } => (FilesErrorKind::Outside, path),
        Error::Conflict { path } => (FilesErrorKind::Conflict, path),
        Error::Late(_) | Error::Stopped(_) | Error::Io { .. } | Error::Watch { .. } => {
            return failed(error);
        }
    };
    match relative(root, path) {
        Some(path) => refused(kind, &path),
        None => failed(error),
    }
}

/// What a path kept inside the root answers when it is not: `outside`, `not-a-folder` for a file
/// on the way to it, each about `path` as the call named it (`resolveInside`).
#[must_use]
pub fn unresolved(path: &str, refusal: Refused<Error>) -> FilesFailure {
    match refusal {
        Refused::Kind(kind) => refused(kind, path),
        Refused::Read(Error::NotAFolder { .. }) => refused(FilesErrorKind::NotAFolder, path),
        Refused::Read(error) => failed(&error),
    }
}

/// The machine's failure, in words with no path in them.
#[must_use]
pub fn failed(error: &Error) -> FilesFailure {
    let words = match error {
        Error::Missing { .. } => "nothing is there".to_owned(),
        Error::NotAFolder { .. } => "a folder on the way is not one".to_owned(),
        Error::NotAFile { .. } => "it is not a file".to_owned(),
        Error::Exists { .. } => "something is there already".to_owned(),
        Error::NotEmpty { .. } => "the folder is not empty".to_owned(),
        Error::IntoItself { .. } => "an entry cannot go under itself".to_owned(),
        Error::Conflict { .. } => "the file changed".to_owned(),
        Error::Late(_) | Error::Stopped(_) => error.to_string(),
        Error::Io { op, source, .. } => format!("cannot {op}: {source}"),
        Error::Watch { .. } => "cannot watch".to_owned(),
    };
    FilesFailure::Failed(words)
}
