//! Watches of this machine's folders as one machine: a root's files watched once however many
//! listen (at most [`MOST_ROOTS`] roots, the least recently used dropped), each change said as the
//! folders it touched; and a harness folder's changed names, one watch per ask.
//!
//! Sans-IO (P1): the machine's watches are the file system adapter's (`FSEvents`, inotify), opened
//! and closed as [`Effect`]s say and reporting back by [`WatchId`]; time is the `now` each call
//! is given, and every wait is a due moment ([`Watches::next_due`]) the shell arms one timer for.

mod events;
mod fold;
mod watched;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use localixd_contracts::ext::files::FilesChanged;

pub use fold::{Change, MOST_DIRS, MOST_EVENTS, MOST_NAMES};
use fold::{Folders, Names};
use watched::Watched;
pub use watched::{MOST_MS, MOST_REARM_MS, QUIET_MS, REARM_MS};

use crate::paths::relative;

/// The most roots watched at once; past it, the least recently used is dropped.
pub const MOST_ROOTS: usize = 48;

/// One opening of a machine watch: its events and failure come back under it, and an id that
/// is not current any more (a watch closed or failed) is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WatchId(u64);

/// One ask to follow a harness folder's names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamesKey(u64);

/// What the watches ask of the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect<L> {
    /// Open a recursive machine watch of `root`; report its events, its failure (or a refusal to
    /// open) and its coming up under `id`.
    Open {
        /// The opening.
        id: WatchId,
        /// The folder, a real path.
        root: PathBuf,
    },
    /// Close the machine watch `id`.
    Close {
        /// The opening.
        id: WatchId,
    },
    /// Tell every listener of `change.root` ([`Watches::listeners`]).
    Changed(FilesChanged),
    /// These listeners no longer hear of `root`: it was dropped to make room. Each is told
    /// `{ dirs: null, git: false, dropped: true }`.
    Dropped {
        /// The root.
        root: String,
        /// Who listened.
        listeners: Vec<L>,
    },
    /// The names changed under the folder `key` follows; `None`: what changed is not known, read
    /// it all again.
    Names {
        /// The ask.
        key: NamesKey,
        /// The names, relative to the folder, each once, in the order they came.
        names: Option<Vec<String>>,
    },
}

#[derive(Debug)]
struct RootWatch<L> {
    watched: Watched<Folders>,
    listeners: BTreeSet<L>,
    used: u64,
}

#[derive(Debug, Clone)]
enum Owner {
    Root(String),
    Names(NamesKey),
}

/// Every watch of this machine's folders.
#[derive(Debug)]
pub struct Watches<L> {
    roots: BTreeMap<String, RootWatch<L>>,
    names: BTreeMap<NamesKey, Watched<Names>>,
    owners: BTreeMap<WatchId, Owner>,
    most_roots: usize,
    uses: u64,
    ids: u64,
}

impl<L: Ord + Clone> Default for Watches<L> {
    fn default() -> Self {
        Self::new(MOST_ROOTS)
    }
}

/// The next id of an opening or an ask.
fn next_id(ids: &mut u64) -> WatchId {
    *ids = ids.saturating_add(1);
    WatchId(*ids)
}

fn changed(root: &str, change: Change) -> FilesChanged {
    FilesChanged {
        root: root.to_owned(),
        dirs: change.dirs,
        git: change.git,
        dropped: None,
    }
}

impl<L: Ord + Clone> Watches<L> {
    /// No watch yet; at most `most_roots` roots at once.
    #[must_use]
    pub fn new(most_roots: usize) -> Self {
        Self {
            roots: BTreeMap::new(),
            names: BTreeMap::new(),
            owners: BTreeMap::new(),
            most_roots: most_roots.max(1),
            uses: 0,
            ids: 0,
        }
    }

    fn open(&mut self, owner: Owner, root: &Path, out: &mut Vec<Effect<L>>) -> WatchId {
        let id = next_id(&mut self.ids);
        self.owners.insert(id, owner);
        out.push(Effect::Open {
            id,
            root: root.to_path_buf(),
        });
        id
    }

    fn close(&mut self, current: Option<WatchId>, out: &mut Vec<Effect<L>>) {
        if let Some(id) = current {
            self.owners.remove(&id);
            out.push(Effect::Close { id });
        }
    }

    /// `listener` hears of changes under `root` (a real path) from now on.
    pub fn watch(&mut self, root: &str, listener: L, out: &mut Vec<Effect<L>>) {
        self.uses = self.uses.saturating_add(1);
        if !self.roots.contains_key(root) {
            self.make_room(out);
            let id = self.open(Owner::Root(root.to_owned()), Path::new(root), out);
            let watched = Watched::new(PathBuf::from(root), Folders::default(), id);
            let made = RootWatch {
                watched,
                listeners: BTreeSet::new(),
                used: 0,
            };
            self.roots.insert(root.to_owned(), made);
        }
        if let Some(shared) = self.roots.get_mut(root) {
            shared.used = self.uses;
            shared.listeners.insert(listener);
        }
    }

    /// `listener` no longer hears of `root`; the root's watch ends with its last listener.
    pub fn unwatch(&mut self, root: &str, listener: &L, out: &mut Vec<Effect<L>>) {
        let Some(shared) = self.roots.get_mut(root) else {
            return;
        };
        shared.listeners.remove(listener);
        if shared.listeners.is_empty()
            && let Some(gone) = self.roots.remove(root)
        {
            self.close(gone.watched.current(), out);
        }
    }

    fn make_room(&mut self, out: &mut Vec<Effect<L>>) {
        while self.roots.len() >= self.most_roots {
            let Some(oldest) = self
                .roots
                .iter()
                .min_by_key(|(_, shared)| shared.used)
                .map(|(root, _)| root.clone())
            else {
                return;
            };
            if let Some(gone) = self.roots.remove(&oldest) {
                self.close(gone.watched.current(), out);
                out.push(Effect::Dropped {
                    root: oldest,
                    listeners: gone.listeners.into_iter().collect(),
                });
            }
        }
    }

    /// Who hears of `root` now.
    pub fn listeners(&self, root: &str) -> impl Iterator<Item = &L> {
        self.roots
            .get(root)
            .into_iter()
            .flat_map(|shared| shared.listeners.iter())
    }

    /// How many roots have a watch now.
    #[must_use]
    pub fn roots(&self) -> usize {
        self.roots.len()
    }

    /// Follows the names changed under `root` (a real path) until [`Watches::unwatch_names`].
    pub fn watch_names(&mut self, root: &str, out: &mut Vec<Effect<L>>) -> NamesKey {
        let key = NamesKey(next_id(&mut self.ids).0);
        let id = self.open(Owner::Names(key), Path::new(root), out);
        let watched = Watched::new(PathBuf::from(root), Names::default(), id);
        self.names.insert(key, watched);
        key
    }

    /// Stops following `key`'s folder: nothing more is said of it.
    pub fn unwatch_names(&mut self, key: NamesKey, out: &mut Vec<Effect<L>>) {
        if let Some(gone) = self.names.remove(&key) {
            self.close(gone.current(), out);
        }
    }
}
