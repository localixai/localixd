//! The machine's recursive watch of a folder: `FSEvents` on macOS, inotify on Linux, through
//! notify's `RecommendedWatcher` only (a polling backend is refused, E5). It reports, as they
//! come, each path that changed under the folder, an event that names nothing (the system dropped
//! what it could not keep: everything may have changed), and the watch failing; folding them into
//! changes, and opening a failed watch again, is `localixd-files`'s `Watches`. What a folder holds
//! when the watch cannot have seen it written (one made under inotify, one moved in whole) is
//! named by one look, on the watch's own task (`looks`).
//!
//! Every report goes into the shell's bounded mailbox: a full one makes the machine's watch
//! thread wait (S6), and the system then keeps or coalesces what happens meanwhile (`FSEvents`
//! sets its rescan flag, inotify reports a queue overflow; both reach the core as an event that
//! names nothing). So a watch is closed with [`Watch::close`], which drops it on the blocking
//! pool: dropping it waits for the watch thread, which may be waiting on the mailbox the shell
//! is draining.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use notify::event::{CreateKind, ModifyKind, RenameMode};
use notify::{
    Config, ErrorKind, Event, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher,
};
use tokio::sync::mpsc::Sender;

use crate::Error;

mod looks;
mod scan;

use looks::{Look, Looks};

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

/// A machine watch, up until [`Watch::close`]. Its looks hold the watcher weakly.
#[derive(Debug)]
pub struct Watch {
    watcher: Arc<RecommendedWatcher>,
    closing: Arc<AtomicBool>,
}

/// Where one watch's reports go, from notify's thread and from its looks.
struct Mailbox<T> {
    tag: T,
    sink: Sender<Watched<T>>,
    closing: Arc<AtomicBool>,
}

impl<T: Copy> Mailbox<T> {
    /// Reports one thing; false once nobody listens or the watch is closing.
    fn send(&self, watched: Watched<T>) -> bool {
        !self.closing.load(Ordering::Acquire) && self.sink.blocking_send(watched).is_ok()
    }

    /// Reports `path` changed (`None`: something did).
    fn seen(&self, path: Option<PathBuf>) -> bool {
        self.send(Watched::Seen {
            tag: self.tag,
            path,
        })
    }

    fn clone_of(&self) -> Self {
        Self {
            tag: self.tag,
            sink: self.sink.clone(),
            closing: Arc::clone(&self.closing),
        }
    }
}

/// What reports a watch's events into the mailbox. Paths come as notify reports them: under the
/// folder as it was named, also when that name goes through a link (`FSEvents` itself names the
/// real place, `/private/var/...` for `/var/...`; notify gives it back, `fsevent.rs:1127`).
struct Reporter<T> {
    mailbox: Mailbox<T>,
    looks: Looks,
    failed: bool,
}

impl<T: Copy + Send + 'static> Reporter<T> {
    fn report(&mut self, result: notify::Result<Event>) {
        if self.failed {
            return;
        }
        match result {
            Ok(event) if event.need_rescan() || event.paths.is_empty() => {
                self.mailbox.seen(None);
            }
            Ok(event) => {
                let asks = asks(&event);
                for path in event.paths {
                    if !self.mailbox.seen(Some(path)) {
                        return;
                    }
                }
                for look in asks {
                    self.looks.ask(look, &self.mailbox);
                }
            }
            // A folder gone between the event and its watch: what is under it changed, by name
            // or not; the watch itself holds.
            Err(error)
                if matches!(
                    error.kind,
                    ErrorKind::PathNotFound | ErrorKind::WatchNotFound
                ) =>
            {
                self.mailbox.seen(None);
            }
            Err(_) => {
                self.failed = true;
                self.mailbox.send(Watched::Failed {
                    tag: self.mailbox.tag,
                });
            }
        }
    }
}

/// The folders `event` says the watch cannot have seen filled: one made, under inotify (only its
/// own entries: notify reports its folders one by one), and one moved to (all it holds: a move is
/// one event on both systems). A rename's new name is the last path (`Both`) or every path
/// (`To`; `Any` on `FSEvents`, which does not say which name is the new one); only one that is a
/// folder now is looked into, so a file renamed over is not.
fn asks(event: &Event) -> Vec<Look> {
    let made = |path: &PathBuf| Look {
        folder: path.clone(),
        deep: false,
    };
    let moved = |path: &PathBuf| {
        let folder = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
        folder.then(|| Look {
            folder: path.clone(),
            deep: true,
        })
    };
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

impl Watch {
    /// Opens a recursive watch of `root`, its reports sent to `sink` under `tag`. Blocking (on
    /// Linux it walks the whole tree to add a watch per folder): run it off the async threads,
    /// inside the runtime (its looks run on the blocking pool). Links are never followed into, so
    /// nothing outside the folder is watched (S2).
    ///
    /// # Errors
    /// [`Error::Watch`] when the machine refuses the watch (no such folder, inotify's limit).
    pub fn open<T: Copy + Send + 'static>(
        root: &Path,
        tag: T,
        sink: Sender<Watched<T>>,
    ) -> Result<Self, Error> {
        let failed = |source| Error::Watch {
            path: root.to_path_buf(),
            source,
        };
        let closing = Arc::new(AtomicBool::new(false));
        let mailbox = Mailbox {
            tag,
            sink,
            closing: Arc::clone(&closing),
        };
        let (looks, asked) = looks::looks();
        let mut reporter = Reporter {
            mailbox: mailbox.clone_of(),
            looks,
            failed: false,
        };
        let config = Config::default()
            .with_follow_symlinks(false)
            .with_event_kinds(EventKindMask::CORE);
        let mut watcher = RecommendedWatcher::new(move |result| reporter.report(result), config)
            .map_err(failed)?;
        watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(failed)?;
        let watcher = Arc::new(watcher);
        asked.start(Arc::downgrade(&watcher), mailbox);
        Ok(Self { watcher, closing })
    }

    /// Stops the watch: nothing more is reported, and the machine's watch is dropped on the
    /// blocking pool, as its thread may be waiting on the mailbox: nobody waits for the drop,
    /// so the shell goes on draining the mailbox the drop may wait on. A look holding the
    /// watcher for a moment drops it instead, on the blocking pool too.
    pub fn close(self) {
        self.closing.store(true, Ordering::Release);
        let watcher = self.watcher;
        drop(tokio::task::spawn_blocking(move || drop(watcher)));
    }
}
