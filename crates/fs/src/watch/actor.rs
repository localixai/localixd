//! The hub's actor: the one owner of the machine watcher and of every folder watched. A folder is
//! given to the machine unless one it is under already is (it is covered), and given when that
//! one goes; so the machine holds only the outermost folders, each once. Who listens under which
//! folder is published to the router as a whole table after each change (a `watch` channel: the
//! router reads the newest, the actor never waits on it).
//!
//! The actor never waits on a listener: notify's handler does not wait (`route`), so changing the
//! watcher (which stops and joins its thread on `FSEvents`, and asks its thread on inotify) always
//! ends; a failure it has to tell is told from a task of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc::{Receiver, WeakSender, channel};
use tokio::sync::{oneshot, watch};

use super::Listener;
use super::looks;
use super::route;

/// One opening on the hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Id(u64);

/// What the hub's handles ask of the actor.
pub(super) enum Command {
    /// Watch `root` for `listener`; answered with the opening, or why the machine refused.
    Open {
        root: PathBuf,
        listener: Arc<dyn Listener>,
        reply: oneshot::Sender<Result<Id, notify::Error>>,
    },
    /// Stop the opening `id` (unknown: nothing).
    Close { id: Id },
    /// Answered once the machine watcher has served one request: every folder its thread was
    /// told of before has its watch (`looks`).
    Settle { reply: oneshot::Sender<()> },
}

/// One listener of one folder, as the router sees it.
#[derive(Clone)]
pub(super) struct Entry {
    pub(super) root: PathBuf,
    pub(super) listener: Arc<dyn Listener>,
}

/// Every listener, as published to the router.
pub(super) type Table = Arc<Vec<Entry>>;

struct Actor {
    /// None while nothing is watched: no thread of the machine's at all.
    watcher: Option<RecommendedWatcher>,
    /// The folders the machine holds: the outermost of the roots, each once.
    given: BTreeSet<PathBuf>,
    entries: BTreeMap<Id, Entry>,
    table: watch::Sender<Table>,
    /// What each new machine watcher's handler sends into.
    events: route::Events,
    next: u64,
}

/// Starts the actor, the router and the looks on the blocking pool.
pub(super) fn start(commands: Receiver<Command>, weak: WeakSender<Command>) {
    let (table, published) = watch::channel(Table::default());
    let (asks, asked) = channel(looks::MOST_WAITING);
    let (events, routed) = route::events();
    route::start(routed, published, looks::Looks::new(asks));
    looks::start(asked, weak);
    let actor = Actor {
        watcher: None,
        given: BTreeSet::new(),
        entries: BTreeMap::new(),
        table,
        events,
        next: 0,
    };
    drop(tokio::task::spawn_blocking(move || actor.serve(commands)));
}

impl Actor {
    fn serve(mut self, mut commands: Receiver<Command>) {
        while let Some(command) = commands.blocking_recv() {
            match command {
                Command::Open {
                    root,
                    listener,
                    reply,
                } => drop(reply.send(self.open(&root, listener))),
                Command::Close { id } => self.close(id),
                Command::Settle { reply } => {
                    if let Some(watcher) = &self.watcher {
                        // An error still means the request was served.
                        drop(watcher.watched_paths());
                    }
                    let _gone = reply.send(());
                }
            }
        }
    }

    /// Watches `root` for `listener`: published first, so nothing the machine reports of it
    /// once given is routed past it, and taken back when the machine refuses. A folder the
    /// machine held under `root` is taken back first and covered by `root` after (the machine
    /// never holds a folder and one under it: inotify drops a subtree with the outer watch).
    fn open(&mut self, root: &Path, listener: Arc<dyn Listener>) -> Result<Id, notify::Error> {
        let id = Id(self.next);
        self.next = self.next.saturating_add(1);
        let entry = Entry {
            root: root.to_path_buf(),
            listener,
        };
        self.entries.insert(id, entry);
        self.publish();
        if self.covered(root) {
            return match folder(root) {
                Ok(()) => Ok(id),
                Err(error) => Err(self.forget(id, error)),
            };
        }
        let inner: Vec<PathBuf> = (self.given.iter())
            .filter(|held| held.starts_with(root))
            .cloned()
            .collect();
        for held in &inner {
            self.take_back(held);
        }
        let given = self.give(root);
        if given.is_err() {
            for held in &inner {
                self.give_or_refuse(held);
            }
        }
        // Between the take back and the give, the inner folders' events may be lost.
        for held in &inner {
            self.everything_under(held);
        }
        match given {
            Ok(()) => Ok(id),
            Err(error) => Err(self.forget(id, error)),
        }
    }

    /// Takes `id` back out of the table after the machine refused it; the error, to answer.
    fn forget(&mut self, id: Id, error: notify::Error) -> notify::Error {
        self.entries.remove(&id);
        self.publish();
        self.idle();
        error
    }

    /// Stops `id`. What the machine holds becomes the outermost of the roots left: what is not
    /// wanted any more is taken back first, then each folder covered by it alone is given, its
    /// listeners told everything may have changed meanwhile, or that their watch failed when the
    /// machine refuses it.
    fn close(&mut self, id: Id) {
        if self.entries.remove(&id).is_none() {
            return;
        }
        self.publish();
        let wanted = outermost(self.entries.values().map(|entry| entry.root.as_path()));
        for held in self.given.difference(&wanted).cloned().collect::<Vec<_>>() {
            self.take_back(&held);
        }
        for root in wanted.difference(&self.given.clone()) {
            if self.give_or_refuse(root) {
                self.everything_under(root);
            }
        }
        self.idle();
    }

    /// Gives `root` to the machine, or tells its listeners their watch failed; whether given.
    fn give_or_refuse(&mut self, root: &Path) -> bool {
        let given = self.give(root).is_ok();
        if !given {
            self.refused(root);
        }
        given
    }

    /// Whether a folder the machine holds already watches `root`.
    fn covered(&self, root: &Path) -> bool {
        self.given.iter().any(|held| root.starts_with(held))
    }

    /// Gives `root` to the machine, making its watcher first when there is none.
    fn give(&mut self, root: &Path) -> Result<(), notify::Error> {
        let watcher = match &mut self.watcher {
            Some(watcher) => watcher,
            None => self.watcher.insert(self.events.watcher(config())?),
        };
        watcher.watch(root, RecursiveMode::Recursive)?;
        self.given.insert(root.to_path_buf());
        Ok(())
    }

    /// Takes `root` back from the machine. An error is a folder already gone: nothing is held.
    fn take_back(&mut self, root: &Path) {
        self.given.remove(root);
        if let Some(watcher) = &mut self.watcher {
            drop(watcher.unwatch(root));
        }
    }

    /// The listeners of `root`, which the machine refused, are told their watch failed and leave
    /// the table.
    fn refused(&mut self, root: &Path) {
        let ids: Vec<Id> = (self.entries.iter())
            .filter(|(_, entry)| entry.root.starts_with(root))
            .map(|(id, _)| *id)
            .collect();
        let listeners: Vec<Arc<dyn Listener>> = (ids.iter())
            .filter_map(|id| self.entries.remove(id))
            .map(|entry| entry.listener)
            .collect();
        self.publish();
        tell(listeners, |listener| listener.fail());
    }

    /// Tells every listener of a folder under `root` that everything may have changed.
    fn everything_under(&self, root: &Path) {
        let listeners: Vec<Arc<dyn Listener>> = (self.entries.values())
            .filter(|entry| entry.root.starts_with(root))
            .map(|entry| Arc::clone(&entry.listener))
            .collect();
        tell(listeners, |listener| {
            listener.seen(None);
        });
    }

    /// Drops the machine watcher, and with it its thread, once nothing is watched.
    fn idle(&mut self) {
        if self.entries.is_empty() {
            self.given.clear();
            self.watcher = None;
        }
    }

    fn publish(&self) {
        self.table
            .send_replace(Arc::new(self.entries.values().cloned().collect()));
    }
}

/// Tells `listeners`, from a task of its own: telling waits on their mailboxes, and the actor
/// never waits on a listener.
fn tell(listeners: Vec<Arc<dyn Listener>>, say: fn(&dyn Listener)) {
    if !listeners.is_empty() {
        drop(tokio::task::spawn_blocking(move || {
            for listener in &listeners {
                say(listener.as_ref());
            }
        }));
    }
}

/// How every machine watcher is made: links not followed (S2), the core kinds of events.
fn config() -> Config {
    Config::default()
        .with_follow_symlinks(false)
        .with_event_kinds(EventKindMask::CORE)
}

/// A covered folder is watched only if it is a folder now, as the machine asks of one it is
/// given.
fn folder(root: &Path) -> Result<(), notify::Error> {
    if std::fs::metadata(root).is_ok_and(|meta| meta.is_dir()) {
        Ok(())
    } else {
        Err(notify::Error::path_not_found().add_path(root.to_path_buf()))
    }
}

/// The outermost of `roots`: each one under none of the others, once.
fn outermost<'a>(roots: impl Iterator<Item = &'a Path>) -> BTreeSet<PathBuf> {
    let sorted: BTreeSet<&Path> = roots.collect();
    let mut kept: BTreeSet<PathBuf> = BTreeSet::new();
    let mut last: Option<&Path> = None;
    // Sorted by components, a folder comes right before everything under it.
    for root in sorted {
        if last.is_some_and(|outer| root.starts_with(outer)) {
            continue;
        }
        kept.insert(root.to_path_buf());
        last = Some(root);
    }
    kept
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use proptest::prelude::*;
    use proptest::test_runner::{Config, RngSeed};

    use super::outermost;

    /// Folders of a small tree, so that some are under others.
    fn folder() -> impl Strategy<Value = PathBuf> {
        prop::collection::vec(prop::sample::select(vec!["a", "b", "ab"]), 1..4)
            .prop_map(|parts| Path::new("/r").join(parts.join("/")))
    }

    proptest! {
        // Seeded, so a failure repeats (V1).
        #![proptest_config(Config {
            rng_seed: RngSeed::Fixed(20_261_201),
            failure_persistence: None,
            ..Config::default()
        })]

        /// Every root is under exactly the kept folders that cover it, none kept is under another,
        /// and only roots are kept.
        #[test]
        fn the_outermost_cover_every_root_once(roots in prop::collection::vec(folder(), 0..12)) {
            let kept = outermost(roots.iter().map(PathBuf::as_path));
            for root in &roots {
                prop_assert_eq!(kept.iter().filter(|outer| root.starts_with(outer)).count(), 1);
            }
            for outer in &kept {
                prop_assert!(roots.contains(outer));
                prop_assert!(!kept.iter().any(|other| other != outer && outer.starts_with(other)));
            }
        }
    }
}
