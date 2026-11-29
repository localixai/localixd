//! How the files and git calls' failures are said to a client, in ACP's codes with the SDK's
//! wording: a refusal's kind in its data, a failure of the machine the daemon's own internal error.

use localixd_contracts::acp::Error;
use localixd_contracts::ext::files::{FILE_CONFLICT, FilesErrorKind};
use localixd_contracts::ext::git::GIT_REFUSED;
use serde_json::json;

use crate::io::{FilesFailure, FolderRead, GitFailure};

/// `-32602` with the SDK's `invalidParams` wording.
fn invalid(why: &str, data: serde_json::Value) -> Error {
    Error::new(-32602, format!("Invalid params: {why}")).data(data)
}

/// The machine failed: `-32603` with what it said as `details` (the SDK's plain `Error`).
fn internal(details: &str) -> Error {
    Error::new(-32603, "Internal error").data(json!({ "details": details }))
}

/// A refusal's kind as its data says it.
fn kind_name(kind: FilesErrorKind) -> serde_json::Value {
    serde_json::to_value(kind).unwrap_or_default()
}

/// A files refusal: `-32602`, `missing` as ACP's resource not found, `conflict` as
/// `-32010`.
pub(crate) fn files_refusal(kind: FilesErrorKind, path: &str) -> Error {
    let data = json!({ "path": path, "kind": kind_name(kind) });
    match kind {
        FilesErrorKind::Outside => invalid("the path leaves the folder", data),
        FilesErrorKind::NotAFile => invalid("not a file", data),
        FilesErrorKind::NotAFolder => invalid("not a folder", data),
        FilesErrorKind::Exists => invalid("something by that name is already there", data),
        FilesErrorKind::NotEmpty => invalid("the folder is not empty", data),
        FilesErrorKind::Missing if path.is_empty() => Error::new(-32002, "Resource not found"),
        FilesErrorKind::Missing => {
            Error::new(-32002, format!("Resource not found: {path}")).data(json!({ "uri": path }))
        }
        FilesErrorKind::Conflict => {
            Error::new(FILE_CONFLICT, "the file changed since the version given").data(data)
        }
    }
}

/// A files call that did not do it.
pub(crate) fn files_failure(failure: &FilesFailure) -> Error {
    match failure {
        FilesFailure::Refused { kind, path } => files_refusal(*kind, path),
        FilesFailure::Failed(words) => internal(words),
    }
}

/// A git call that did not end with an answer: git's refusal
/// as `-32011`, a hidden path as `-32602` naming it `outside`.
pub(crate) fn git_failure(failure: &GitFailure) -> Error {
    match failure {
        GitFailure::Refused(refusal) => {
            let data = serde_json::to_value(refusal).unwrap_or_default();
            Error::new(GIT_REFUSED, refusal.message.clone()).data(data)
        }
        GitFailure::Hidden { path } => invalid(
            &format!("outside: {path}"),
            json!({ "path": path, "kind": kind_name(FilesErrorKind::Outside) }),
        ),
        GitFailure::Failed(words) => internal(words),
    }
}

/// A root that is not a folder on this machine, by the path as written; the
/// real path of one that is.
pub(crate) fn work_folder(root: &str, read: FolderRead) -> Result<String, Error> {
    match read {
        FolderRead::Real(path) => Ok(path),
        FolderRead::Missing => Err(invalid(
            "no such folder on this machine",
            json!({ "cwd": root }),
        )),
        FolderRead::NotAFolder => Err(invalid("not a folder", json!({ "cwd": root }))),
    }
}
