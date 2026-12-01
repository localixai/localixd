//! The machine's recursive watches of folders: `FSEvents` on macOS, inotify on Linux, through
//! notify's `RecommendedWatcher` only (a polling backend is refused, E5). It reports, as they
//! come, each path that changed under a folder, an event that names nothing (the system dropped
//! what it could not keep: everything may have changed), and a watch failing; folding them into
//! changes, and opening a failed watch again, is `localixd-files`'s `Watches`. What a folder holds
//! when the watch cannot have seen it written (one made under inotify, one moved in whole) is
//! named by one look (`looks`).
//!
//! Every folder is watched by one machine watcher, the [`Hub`]'s: one `FSEvents` stream and one
//! thread however many folders, where a watcher each cost a thread that wakes twice a second at
//! rest (notify's run loop rechecks its stop flag on that period). A folder under one already
//! watched is covered by it and given to the machine only when that one goes (`actor`), so the
//! machine never holds two recursive watches of one tree (inotify drops a whole subtree with its
//! root's watch).
//!
//! Three tasks on the blocking pool, and only messages between them (P2): the actor owns the
//! machine watcher and the folders, and publishes who listens where; notify's handler hands each
//! event to the router without waiting (`route`), so a watcher being changed never waits on a
//! listener; the router names each event to the listeners of the folders it is under, waiting on
//! each one's bounded mailbox (S6). A router too far behind loses events, and each listener is
//! told then that everything may have changed, as the system says it when its own queue fills.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::mpsc::{Sender, channel};
use tokio::sync::oneshot;

use crate::Error;

mod actor;
mod looks;
mod route;
mod scan;

use actor::Command;

/// How many commands may wait for the actor; past it an opener waits, a close is sent later.
const MOST_COMMANDS: usize = 64;

/// What a machine watch reports, under the tag it was opened with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Watched<T> {
    /// `path` (absolute, under the folder as it was given) changed; `None`: something did, the
    /// system cannot say what.
    Seen {
        /// The opening.
        tag: T,
        /// What changed.
        path: Option<PathBuf>,
    },
    /// The watch failed: nothing more is reported under this tag.
    Failed {
        /// The opening.
        tag: T,
    },
}

/// The one machine watcher of a daemon's folders. Cheap to clone; every clone opens on the same
/// watcher, which ends when the last clone and the last [`Watch`] are gone.
#[derive(Debug, Clone)]
pub struct Hub {
    commands: Sender<Command>,
}

impl Hub {
    /// Starts the hub's tasks on the blocking pool: call it inside the runtime. The machine
    /// watcher itself is made at the first folder and dropped after the last.
    #[must_use]
    pub fn start() -> Self {
        let (commands, received) = channel(MOST_COMMANDS);
        actor::start(received, commands.downgrade());
        Self { commands }
    }

    /// Opens a recursive watch of `root`, its reports sent to `sink` under `tag`. Blocking (the
    /// actor may be giving the machine a folder, and on Linux that walks the whole tree to add a
    /// watch per folder): run it off the async threads. Links are never followed into, so nothing
    /// outside the folder is watched (S2).
    ///
    /// # Errors
    /// [`Error::Watch`] when the machine refuses the watch (no such folder, inotify's limit) or
    /// the hub has stopped.
    pub fn open<T: Copy + Send + Sync + 'static>(
        &self,
        root: &Path,
        tag: T,
        sink: Sender<Watched<T>>,
    ) -> Result<Watch, Error> {
        let failed = |source| Error::Watch {
            path: root.to_path_buf(),
            source,
        };
        let stopped = || failed(notify::Error::generic("the watch hub has stopped"));
        let closing = Arc::new(AtomicBool::new(false));
        let mailbox = Mailbox {
            tag,
            sink,
            closing: Arc::clone(&closing),
        };
        let (reply, answer) = oneshot::channel();
        let open = Command::Open {
            root: root.to_path_buf(),
            listener: Arc::new(mailbox),
            reply,
        };
        self.commands
            .blocking_send(open)
            .map_err(|_stopped| stopped())?;
        let id = (answer.blocking_recv())
            .map_err(|_stopped| stopped())?
            .map_err(failed)?;
        Ok(Watch {
            id,
            closing,
            commands: self.commands.clone(),
        })
    }
}

/// One folder watched for one listener, up until [`Watch::close`].
#[derive(Debug)]
pub struct Watch {
    id: actor::Id,
    closing: Arc<AtomicBool>,
    commands: Sender<Command>,
}

impl Watch {
    /// Stops the watch: nothing more is reported under its tag, and the actor gives the folder
    /// back to the machine once nobody else listens under it. Never waits: a full command queue
    /// takes the close from a task of its own (inside the runtime).
    pub fn close(self) {
        self.closing.store(true, Ordering::Release);
        let close = Command::Close { id: self.id };
        if let Err(TrySendError::Full(close)) = self.commands.try_send(close) {
            let commands = self.commands;
            drop(tokio::spawn(async move { commands.send(close).await }));
        }
    }
}

/// Who hears of a folder, without its tag's type: the router and the looks speak to it so.
trait Listener: Send + Sync {
    /// Reports `path` changed (`None`: something did); false once nobody listens or the watch is
    /// closing. Waits while the mailbox is full (S6).
    fn seen(&self, path: Option<PathBuf>) -> bool;
    /// Reports the watch failed, once; nothing is reported under it after.
    fn fail(&self);
}

/// Where one watch's reports go.
struct Mailbox<T> {
    tag: T,
    sink: Sender<Watched<T>>,
    closing: Arc<AtomicBool>,
}

impl<T: Copy + Send + Sync> Listener for Mailbox<T> {
    fn seen(&self, path: Option<PathBuf>) -> bool {
        let seen = Watched::Seen {
            tag: self.tag,
            path,
        };
        !self.closing.load(Ordering::Acquire) && self.sink.blocking_send(seen).is_ok()
    }

    fn fail(&self) {
        if !self.closing.swap(true, Ordering::AcqRel) {
            drop(self.sink.blocking_send(Watched::Failed { tag: self.tag }));
        }
    }
}
