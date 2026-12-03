//! What a long command is doing, for a person watching it: its steps as each starts and ends, and
//! the bytes of a download as they come. A command tells a [`Progress`]; a terminal draws it
//! (`term.rs`), and with no person at a terminal nothing does ([`Progress::none`]). Steps go by a
//! bounded channel and a download's bytes by atomics (P2): the thread reading the download writes
//! them, the drawer reads them at its next frame.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use localixd_http::Seen;
use tokio::sync::mpsc;

mod term;
mod view;

pub use term::{Watching, watch};
pub use view::{Look, View};

/// What a command says of a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A step began; `download` when its bytes are counted.
    Started {
        /// What it does, as a person reads it.
        label: String,
        /// Whether it is a download.
        download: bool,
    },
    /// The step that began last ended, well or not.
    Ended {
        /// Whether it did what it set out to.
        ok: bool,
    },
}

/// A download's bytes so far and the size the server declared ([`UNKNOWN`] when it did not).
#[derive(Debug)]
pub struct Bytes {
    seen: AtomicU64,
    total: AtomicU64,
}

/// The total of a download whose server declared no size.
pub const UNKNOWN: u64 = u64::MAX;

impl Default for Bytes {
    fn default() -> Self {
        Self {
            seen: AtomicU64::new(0),
            total: AtomicU64::new(UNKNOWN),
        }
    }
}

impl Bytes {
    /// The bytes so far, and the declared size when there is one.
    #[must_use]
    pub fn read(&self) -> (u64, Option<u64>) {
        let total = self.total.load(Ordering::Relaxed);
        (
            self.seen.load(Ordering::Relaxed),
            (total != UNKNOWN).then_some(total),
        )
    }

    fn set(&self, seen: u64, total: Option<u64>) {
        self.seen.store(seen, Ordering::Relaxed);
        self.total
            .store(total.unwrap_or(UNKNOWN), Ordering::Relaxed);
    }
}

/// Where a command tells its steps: to a drawer, or nowhere.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    sender: Option<mpsc::Sender<Event>>,
    bytes: Arc<Bytes>,
}

impl Progress {
    /// A progress nobody watches: every step is told to nothing.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    fn to(sender: mpsc::Sender<Event>, bytes: Arc<Bytes>) -> Self {
        Self {
            sender: Some(sender),
            bytes,
        }
    }

    /// Runs `work` as the step `label`: begun before it, ended with how it went.
    ///
    /// # Errors
    /// What `work` fails with.
    pub async fn step<T, E>(
        &self,
        label: impl Into<String>,
        work: impl Future<Output = Result<T, E>>,
    ) -> Result<T, E> {
        self.run(label.into(), false, work).await
    }

    /// [`Progress::step`] for a download, whose bytes [`Progress::seen`] counts.
    ///
    /// # Errors
    /// What `work` fails with.
    pub async fn download<T, E>(
        &self,
        label: impl Into<String>,
        work: impl Future<Output = Result<T, E>>,
    ) -> Result<T, E> {
        self.bytes.set(0, None);
        self.run(label.into(), true, work).await
    }

    /// What a download tells as it goes, kept for the drawer's next frame.
    #[must_use]
    pub fn seen(&self) -> Seen {
        let bytes = Arc::clone(&self.bytes);
        Arc::new(move |seen, total| bytes.set(seen, total))
    }

    async fn run<T, E>(
        &self,
        label: String,
        download: bool,
        work: impl Future<Output = Result<T, E>>,
    ) -> Result<T, E> {
        self.send(Event::Started { label, download }).await;
        let ended = work.await;
        self.send(Event::Ended { ok: ended.is_ok() }).await;
        ended
    }

    async fn send(&self, event: Event) {
        if let Some(sender) = &self.sender {
            // A drawer that stopped (the terminal went away) costs the drawing, not the command.
            drop(sender.send(event).await);
        }
    }
}
