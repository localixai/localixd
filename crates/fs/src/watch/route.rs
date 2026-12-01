//! From the machine watcher to the listeners. Notify's handler only hands each event over,
//! never waiting (`try_send`): the actor changes the watcher while events come, and the watcher's
//! thread must stay free for it. The router, on a task of its own, names each event to every
//! listener of a folder it is under, waiting on their bounded mailboxes (S6). When the router is
//! too far behind, the handler drops the event and leaves a mark, and the router tells every
//! listener that everything may have changed: the system says the same when its own queue fills
//! (`FSEvents`' rescan flag, inotify's overflow). The mark is read with the next event, and there
//! always is one: an event is dropped only when the queue is full.
//!
//! Paths come as notify reports them: under the folder as it was named, also when that name goes
//! through a link (`FSEvents` names the real place, `/private/var/...` for `/var/...`; notify
//! gives it back, `fsevent.rs:1127`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use notify::event::{CreateKind, ModifyKind, RenameMode};
use notify::{Config, ErrorKind, Event, EventKind, RecommendedWatcher, Watcher};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::mpsc::{Receiver, Sender, channel};
use tokio::sync::watch;

use super::actor::{Entry, Table};
use super::looks::{Look, Looks};
use super::scan;

/// How many events may wait for the router; past it they are said as "everything may have
/// changed" (S6).
const MOST_QUEUED: usize = 1024;

/// The handlers' side: where every machine watcher sends.
pub(super) struct Events {
    queue: Sender<notify::Result<Event>>,
    lost: Sender<()>,
}

/// The router's side.
pub(super) struct Routed {
    queue: Receiver<notify::Result<Event>>,
    lost: Receiver<()>,
}

/// The two sides of the hub's events.
pub(super) fn events() -> (Events, Routed) {
    let (queue, queued) = channel(MOST_QUEUED);
    // One mark is enough: it says everything, however many events were dropped.
    let (lost, marked) = channel(1);
    (
        Events { queue, lost },
        Routed {
            queue: queued,
            lost: marked,
        },
    )
}

impl Events {
    /// A machine watcher whose handler hands its events to the router without waiting.
    pub(super) fn watcher(&self, config: Config) -> notify::Result<RecommendedWatcher> {
        let queue = self.queue.clone();
        let lost = self.lost.clone();
        let handler = move |result| {
            if let Err(TrySendError::Full(_)) = queue.try_send(result) {
                let _marked = lost.try_send(());
            }
        };
        RecommendedWatcher::new(handler, config)
    }
}

/// Starts the router on the blocking pool; it ends when every machine watcher and the actor are
/// gone.
pub(super) fn start(routed: Routed, table: watch::Receiver<Table>, looks: Looks) {
    let Routed {
        mut queue,
        mut lost,
    } = routed;
    drop(tokio::task::spawn_blocking(move || {
        while let Some(result) = queue.blocking_recv() {
            let table = table.borrow().clone();
            if lost.try_recv().is_ok() {
                for entry in table.iter() {
                    entry.listener.seen(None);
                }
            }
            route(result, &table, &looks);
        }
    }));
}

/// Names one event of the machine to the listeners it concerns.
fn route(result: notify::Result<Event>, table: &[Entry], looks: &Looks) {
    match result {
        Ok(event) if event.need_rescan() || event.paths.is_empty() => {
            for entry in near(table, &event.paths) {
                entry.listener.seen(None);
            }
        }
        Ok(event) => {
            for path in &event.paths {
                for entry in table.iter().filter(|entry| path.starts_with(&entry.root)) {
                    entry.listener.seen(Some(path.clone()));
                }
            }
            for (folder, deep) in asks(&event) {
                for entry in table.iter().filter(|entry| folder.starts_with(&entry.root)) {
                    looks.ask(Look {
                        folder: folder.clone(),
                        deep,
                        listener: Arc::clone(&entry.listener),
                    });
                }
            }
        }
        // A folder gone between the event and its watch: what is under it changed, by name or
        // not; the watch itself holds.
        Err(error)
            if matches!(
                error.kind,
                ErrorKind::PathNotFound | ErrorKind::WatchNotFound
            ) =>
        {
            for entry in near(table, &error.paths) {
                entry.listener.seen(None);
            }
        }
        Err(error) => {
            for entry in near(table, &error.paths) {
                entry.listener.fail();
            }
        }
    }
}

/// The listeners `paths` concern as a whole: of a folder under one of them or above it (one
/// gone takes everything under it); every listener when the system names no path.
fn near<'a>(table: &'a [Entry], paths: &'a [PathBuf]) -> impl Iterator<Item = &'a Entry> {
    table.iter().filter(move |entry| {
        paths.is_empty()
            || paths
                .iter()
                .any(|path| path.starts_with(&entry.root) || entry.root.starts_with(path))
    })
}

/// The folders `event` says the watch cannot have seen filled, with whether to look into their
/// folders too: one made, under inotify (only its own entries: notify reports its folders one by
/// one), and one moved to (all it holds: a move is one event on both systems). A rename's new
/// name is the last path (`Both`) or every path (`To`; `Any` on `FSEvents`, which does not say
/// which name is the new one); only one that is a folder now is looked into, so a file renamed
/// over is not.
fn asks(event: &Event) -> Vec<(PathBuf, bool)> {
    let made = |path: &PathBuf| (path.clone(), false);
    let moved = |path: &PathBuf| is_folder(path).then(|| (path.clone(), true));
    let renamed = |mode| matches!(event.kind, EventKind::Modify(ModifyKind::Name(m)) if m == mode);
    if scan::LOOKS_INTO_NEW_FOLDERS && matches!(event.kind, EventKind::Create(CreateKind::Folder)) {
        event.paths.iter().map(made).collect()
    } else if renamed(RenameMode::Both) {
        event.paths.last().and_then(moved).into_iter().collect()
    } else if renamed(RenameMode::To) || renamed(RenameMode::Any) {
        event.paths.iter().filter_map(moved).collect()
    } else {
        Vec::new()
    }
}

/// Whether `path` is a folder now; a link is not one (S2).
fn is_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}
