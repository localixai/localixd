//! One machine watch kept up and its events settled, for a root's files and for a harness
//! folder's names alike. Every wait is a due moment, never a period (E5): a burst is
//! said once the watch has been quiet for [`QUIET_MS`], or [`MOST_MS`] after its first event
//! however long it goes on; a watch that fails is opened again once, at a moment that doubles
//! from [`REARM_MS`] while it keeps failing, up to [`MOST_REARM_MS`]. That a watch is lost is
//! said when it fails and when it comes back, never at an attempt that fails again.

use std::path::PathBuf;
use std::time::Duration;

use localixd_contracts::time::Now;

use super::WatchId;
use super::fold::Fold;

/// How long a watch must be quiet before what changed is said.
pub const QUIET_MS: u64 = 100;
/// The longest a burst waits to be said.
pub const MOST_MS: u64 = 1000;
/// A watch that failed is opened again after this, doubled each time it fails.
pub const REARM_MS: u64 = 1000;
/// The longest wait before a failed watch is opened again.
pub const MOST_REARM_MS: u64 = 60_000;

const fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// Where a machine watch stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    /// Asked to open as `id`; `again` after a failure, so its coming up is said.
    Opening { id: WatchId, again: bool },
    /// Up as `id`.
    Up { id: WatchId },
    /// Failed; opened again at `at`.
    Down { at: Now },
}

/// A watch of `root`: its machine watch kept up, its events folded by `F` and settled.
#[derive(Debug)]
pub(crate) struct Watched<F> {
    pub(crate) root: PathBuf,
    pub(crate) fold: F,
    first: Option<Now>,
    last: Now,
    kept: Kept,
    backoff: u64,
}

impl<F: Fold> Watched<F> {
    /// A watch of `root` whose machine watch is asked to open as `id`.
    pub(crate) fn new(root: PathBuf, fold: F, id: WatchId) -> Self {
        Self {
            root,
            fold,
            first: None,
            last: Now::default(),
            kept: Kept::Opening { id, again: false },
            backoff: REARM_MS,
        }
    }

    /// The machine watch asked for or up, if any.
    pub(crate) const fn current(&self) -> Option<WatchId> {
        match self.kept {
            Kept::Opening { id, .. } | Kept::Up { id } => Some(id),
            Kept::Down { .. } => None,
        }
    }

    /// One event at `now`; `path` relative to the root, `None` for one that names nothing.
    pub(crate) fn seen(&mut self, now: Now, path: Option<&str>) {
        self.fold.seen(path);
        self.first.get_or_insert(now);
        self.last = self.last.max(now);
    }

    /// When the burst is said: [`QUIET_MS`] after its last event, at most [`MOST_MS`] after its
    /// first.
    pub(crate) fn settles(&self) -> Option<Now> {
        self.first
            .map(|first| first.after(ms(MOST_MS)).min(self.last.after(ms(QUIET_MS))))
    }

    /// The earliest moment this watch has something to do.
    pub(crate) fn due(&self) -> Option<Now> {
        let rearm = match self.kept {
            Kept::Down { at } => Some(at),
            Kept::Opening { .. } | Kept::Up { .. } => None,
        };
        match (self.settles(), rearm) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// The burst, if it is settled by `now`: what to say.
    pub(crate) fn settle(&mut self, now: Now) -> Option<F::Said> {
        if self.settles().is_none_or(|at| at > now) {
            return None;
        }
        self.first = None;
        self.fold.take()
    }

    /// Whether the machine watch is due to be opened again by `now`: then it is asked to open as
    /// `id`.
    pub(crate) fn reopen(&mut self, now: Now, id: impl FnOnce() -> WatchId) -> Option<WatchId> {
        match self.kept {
            Kept::Down { at } if at <= now => {
                let id = id();
                self.kept = Kept::Opening { id, again: true };
                Some(id)
            }
            Kept::Down { .. } | Kept::Opening { .. } | Kept::Up { .. } => None,
        }
    }

    /// The machine watch `id` is up: what to say when it came back after a failure.
    pub(crate) fn opened(&mut self, id: WatchId) -> Option<F::Said> {
        match self.kept {
            Kept::Opening { id: asked, again } if asked == id => {
                self.kept = Kept::Up { id };
                again.then(|| {
                    self.backoff = REARM_MS;
                    self.lost()
                })
            }
            Kept::Opening { .. } | Kept::Up { .. } | Kept::Down { .. } => None,
        }
    }

    /// The machine watch `id` failed, or could not be opened, at `now`: what to say at once, and
    /// the watch opened again later. Nothing for a watch that is not the current one, and nothing
    /// when it was being opened again after a failure: what was lost was said then, and nothing
    /// was seen since (a folder that does not exist yet would otherwise say it at every attempt,
    /// and each saying reads the machine again). Its coming up says it once more ([`Self::opened`]).
    pub(crate) fn failed(&mut self, now: Now, id: WatchId) -> Option<F::Said> {
        if self.current() != Some(id) {
            return None;
        }
        let again = matches!(self.kept, Kept::Opening { again: true, .. });
        self.kept = Kept::Down {
            at: now.after(ms(self.backoff)),
        };
        self.backoff = self.backoff.saturating_mul(2).min(MOST_REARM_MS);
        (!again).then(|| self.lost())
    }

    /// What is said when the watch is lost or back: what changed meanwhile was not seen.
    fn lost(&mut self) -> F::Said {
        if F::LOST_CLEARS {
            self.first = None;
        }
        self.fold.lost()
    }
}
