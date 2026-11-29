//! The watch's own task that looks into folders the machine's watch cannot have seen filled: a
//! folder made under an inotify watch (its own watch is added only after its creation is read,
//! so a file written in it before then is never reported) and a folder moved in whole (on both
//! systems, one event for the folder and none for what it holds).
//!
//! The event handler runs on notify's thread and only hands the folder over ([`Looks::ask`]);
//! the look waits for that thread first. On Linux notify adds a new folder's watch after the
//! handler returns, on the same thread, before it serves any request: so one request to it
//! answered ([`Watcher::watched_paths`]) means every folder handed over before the request has
//! its watch. A file written before that is found by the look, one written after gives its own
//! event; a file named twice is one change in the fold. No timer, no second look (E5).

use std::path::PathBuf;
use std::sync::Weak;

use notify::{RecommendedWatcher, Watcher};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::mpsc::{Receiver, Sender, channel};

use super::Mailbox;
use super::scan::scan;

/// How many folders may wait for their look; past it a folder is said as "read again" (S6).
const MOST_WAITING: usize = 256;

/// One folder to look into.
#[derive(Debug)]
pub(super) struct Look {
    /// The folder, under the root's name as the watch reported it.
    pub(super) folder: PathBuf,
    /// Its folders too (one moved in whole), or only its own entries (one just made, whose
    /// folders notify reports one by one, each after its watch is added).
    pub(super) deep: bool,
}

/// The handler's side: where folders are handed over.
pub(super) struct Looks {
    asks: Sender<Look>,
}

/// The task's side, until it is started with the watcher it waits on.
pub(super) struct Asked(Receiver<Look>);

/// The two sides of one watch's looks.
pub(super) fn looks() -> (Looks, Asked) {
    let (asks, asked) = channel(MOST_WAITING);
    (Looks { asks }, Asked(asked))
}

impl Looks {
    /// Hands `look` over without waiting (notify's thread must go on to add the watch the look
    /// waits for); a full queue says "read again" at once, a closed one nothing (closing).
    pub(super) fn ask<T: Copy>(&self, look: Look, mailbox: &Mailbox<T>) {
        if let Err(TrySendError::Full(_)) = self.asks.try_send(look) {
            mailbox.seen(None);
        }
    }
}

impl Asked {
    /// Starts the task on the blocking pool. It holds the watcher weakly (the watcher's handler
    /// holds the task's sender), and ends when the watcher is dropped.
    pub(super) fn start<T: Copy + Send + 'static>(
        self,
        watcher: Weak<RecommendedWatcher>,
        mailbox: Mailbox<T>,
    ) {
        let Self(mut asked) = self;
        drop(tokio::task::spawn_blocking(move || {
            let mut batch = Vec::with_capacity(MOST_WAITING);
            while let Some(first) = asked.blocking_recv() {
                batch.push(first);
                while let Ok(more) = asked.try_recv() {
                    batch.push(more);
                }
                if !settled(&watcher) {
                    return;
                }
                for look in batch.drain(..) {
                    scan(&look.folder, look.deep, |path| mailbox.seen(path));
                }
            }
        }));
    }
}

/// Waits until notify's thread has served one request, so every folder handed over before it
/// has its own watch; false once the watcher is gone.
fn settled(watcher: &Weak<RecommendedWatcher>) -> bool {
    watcher
        .upgrade()
        .is_some_and(|watcher| watcher.watched_paths().is_ok())
}
