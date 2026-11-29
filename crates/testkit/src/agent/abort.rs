//! A signal raised once, as the TypeScript fake's `AbortSignal`s and settled promises are.

use std::rc::Rc;
use tokio::sync::watch;

/// A signal raised once and seen by everyone who waits on it: a request's cancel, a turn's
/// abort, the end of a replay or of the connection.
#[derive(Debug, Clone)]
pub struct Abort(Rc<watch::Sender<bool>>);

impl Default for Abort {
    fn default() -> Self {
        Self(Rc::new(watch::channel(false).0))
    }
}

impl Abort {
    /// Raises it; the second time is nothing.
    pub fn abort(&self) {
        self.0.send_replace(true);
    }

    /// Whether it was raised.
    #[must_use]
    pub fn aborted(&self) -> bool {
        *self.0.borrow()
    }

    /// Waits until it is raised.
    pub async fn wait(&self) {
        let mut seen = self.0.subscribe();
        // The sender lives in `self`, so the wait ends only when it is raised.
        let _raised = seen.wait_for(|raised| *raised).await;
    }
}
