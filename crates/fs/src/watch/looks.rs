//! The hub's own task that looks into folders the machine watch cannot have seen filled: a folder
//! made under an inotify watch (its own watch is added only after its creation is read, so a file
//! written in it before then is never reported) and a folder moved in whole (on both systems, one
//! event for the folder and none for what it holds).
//!
//! The router hands each folder over ([`Looks::ask`]); the look first waits for the machine
//! watcher to serve one request, through the actor. On Linux notify adds a new folder's watch
//! after the handler returns, on the same thread, before it serves any request: the router reads
//! an event only after the handler handed it over, so one request answered after that means the
//! folder has its watch. A file written before then is found by the look, one written after gives
//! its own event; a file named twice is one change in the fold. No timer, no second look (E5).

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::mpsc::{Receiver, Sender, WeakSender};
use tokio::sync::oneshot;

use super::Listener;
use super::actor::Command;
use super::scan::scan;

/// How many folders may wait for their look; past it a folder is said as "read again" (S6).
pub(super) const MOST_WAITING: usize = 256;

/// One folder to look into, for one listener.
pub(super) struct Look {
    /// The folder, under the root's name as the watch reported it.
    pub(super) folder: PathBuf,
    /// Its folders too (one moved in whole), or only its own entries (one just made, whose
    /// folders notify reports one by one, each after its watch is added).
    pub(super) deep: bool,
    /// Who hears of what it holds.
    pub(super) listener: Arc<dyn Listener>,
}

/// The router's side: where folders are handed over.
pub(super) struct Looks {
    asks: Sender<Look>,
}

impl Looks {
    pub(super) fn new(asks: Sender<Look>) -> Self {
        Self { asks }
    }

    /// Hands `look` over without waiting; a full queue says "read again" to its listener at
    /// once, a closed one nothing (the hub is stopping).
    pub(super) fn ask(&self, look: Look) {
        if let Err(TrySendError::Full(look)) = self.asks.try_send(look) {
            look.listener.seen(None);
        }
    }
}

/// Starts the task on the blocking pool. It holds the actor weakly (the actor's router holds the
/// task's sender), and ends when the router or the actor is gone.
pub(super) fn start(mut asked: Receiver<Look>, actor: WeakSender<Command>) {
    drop(tokio::task::spawn_blocking(move || {
        let mut batch = Vec::with_capacity(MOST_WAITING);
        while let Some(first) = asked.blocking_recv() {
            batch.push(first);
            while let Ok(more) = asked.try_recv() {
                batch.push(more);
            }
            if !settled(&actor) {
                return;
            }
            for look in batch.drain(..) {
                scan(&look.folder, look.deep, |path| look.listener.seen(path));
            }
        }
    }));
}

/// Waits until the machine watcher has served one request, so every folder handed over before
/// it has its own watch; false once the actor is gone.
fn settled(actor: &WeakSender<Command>) -> bool {
    let Some(actor) = actor.upgrade() else {
        return false;
    };
    let (reply, answer) = oneshot::channel();
    actor.blocking_send(Command::Settle { reply }).is_ok() && answer.blocking_recv().is_ok()
}
