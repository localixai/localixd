//! Every read of the machine bounded and off the async threads (async-spawn-blocking): it runs
//! on tokio's blocking pool and is given up on at its deadline (the daemon's is
//! `localixd_files::bounded::READ_DEADLINE`, 2 s), so a path that never answers holds one
//! blocking thread and the call that waits on it, never the shell. Joining a read still in flight
//! instead of asking again is the caller's, with `localixd_files::bounded::Reads`.

use std::time::Duration;

use crate::Error;

/// `read` run off the async threads, given up on after `deadline`: one timer for one known
/// moment (E5).
///
/// # Errors
/// What `read` failed with; [`Error::Late`] past the deadline; [`Error::Stopped`] when its
/// thread stopped first.
pub async fn bounded<T, F>(deadline: Duration, read: F) -> Result<T, Error>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, Error> + Send + 'static,
{
    match tokio::time::timeout(deadline, tokio::task::spawn_blocking(read)).await {
        Err(_elapsed) => Err(Error::Late(deadline)),
        Ok(Err(stopped)) => Err(Error::Stopped(stopped)),
        Ok(Ok(answer)) => answer,
    }
}
