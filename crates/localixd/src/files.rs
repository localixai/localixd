//! The shell's half of `_ai.localix/files/*`: a [`FilesCall`] the core gated and serialized,
//! carried out with the file system adapter (`localixd-fs`) and decided by `localixd-files`.
//!
//! - [`ops`]: list, read, write, mkdir, rename, delete, each one blocking call off the async
//!   threads (async-spawn-blocking), its path kept inside the root first (S2).
//! - [`search`]: the listings searches share ([`FilesLink`], one task that owns them, P2),
//!   read from `git ls-files` when the root is in a repository, else by a walk.
//! - [`follow`]: the roots followed for `_ai.localix/files/watch`, and the git folder above a
//!   root that does not hold its own, watched with it (the watches' task, `crate::watch`).
//! - [`failure`]: what a client is told when a call is refused, and the words when it fails.

pub mod failure;
pub mod follow;
mod held;
pub mod ops;
pub mod search;

#[cfg(test)]
mod tests;

use localixd_core::{FilesCall, FilesDone, FilesFailure, FilesOp};
use localixd_files::bounded::READ_DEADLINE;

pub use search::FilesLink;

/// How long a change may take before its request is answered as failed. A change is not given
/// up on as quickly as a read (2 s): a write of megabytes to a slow disk is no fault, and while
/// it runs the core holds the next write of that file (one at a time). Past this, the disk is
/// taken as hung; the change may still end on its blocking thread after the answer.
pub const CHANGE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);

/// Carries out `call` and says what it did, or why not. After a change, every search listing
/// is read again on its next search (`Searches.forget`), whether the change was made or not.
///
/// # Errors
/// A refusal the client is told (`FilesFailure::Refused`), or the machine's failure.
pub async fn carry(link: &FilesLink, call: FilesCall) -> Result<FilesDone, FilesFailure> {
    let FilesCall { root, op } = call;
    let changes = op.changes();
    let deadline = if changes {
        CHANGE_DEADLINE
    } else {
        READ_DEADLINE
    };
    let done = match op {
        FilesOp::List { path } => {
            ops::blocking(deadline, move || ops::list(&root, path.as_str())).await
        }
        FilesOp::Read { path } => {
            ops::blocking(deadline, move || ops::read(&root, path.as_str())).await
        }
        FilesOp::Write {
            path,
            content,
            base,
        } => {
            let file = (root.clone(), path.as_str().to_owned());
            let bytes = content.into_bytes();
            let write = move || ops::write(&root, path.as_str(), &bytes, base.as_deref());
            held_change(link, file, deadline, write).await
        }
        FilesOp::Mkdir { path } => {
            ops::blocking(deadline, move || ops::mkdir(&root, path.as_str())).await
        }
        FilesOp::Rename { from, to } => {
            ops::blocking(deadline, move || {
                ops::rename(&root, from.as_str(), to.as_str())
            })
            .await
        }
        FilesOp::Delete { path, recursive } => {
            ops::blocking(deadline, move || {
                ops::delete(&root, path.as_str(), recursive)
            })
            .await
        }
        FilesOp::Search { query, limit } => search::search(link, &root, &query, limit).await,
    };
    if changes {
        link.forget().await;
    }
    done
}

/// `work` on `file` (its root and its path) once that file's writes before it have ended,
/// answered failed past `deadline`, the file held until `work` really ends (`held`).
async fn held_change<T, F>(
    link: &FilesLink,
    (root, path): (String, String),
    deadline: std::time::Duration,
    work: F,
) -> Result<T, FilesFailure>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, FilesFailure> + Send + 'static,
{
    let Some(held) = link.hold(root, path).await else {
        return Err(FilesFailure::Failed(
            "the daemon's files task is gone".to_owned(),
        ));
    };
    ops::blocking(deadline, move || {
        let _held = held;
        work()
    })
    .await
}
