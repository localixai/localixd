//! What a burst of a watch's events comes to: a root's paths folded into their folders, or a
//! harness
//! folder's names kept as they came.

use std::collections::{BTreeSet, HashSet};

use crate::paths::folder_of;
use crate::units::cmp16;

/// More folders than this in one change is said as "read again what is open" (`dirs: null`).
pub const MOST_DIRS: usize = 64;
/// More raw events than this before a change is said: "read again", the paths not looked at.
pub const MOST_EVENTS: usize = 1024;
/// More names than this before they are said is said as `null`: read the root again.
pub const MOST_NAMES: usize = 1024;

/// What a burst of events folds into, and what the watch says when it is lost or back.
pub(crate) trait Fold {
    /// What it says.
    type Said;
    /// Whether losing the watch drops what was pending (and its due moment) too.
    const LOST_CLEARS: bool;
    /// One event: a path relative to the root, or `None` for one that names nothing (the system
    /// dropped what it could not keep).
    fn seen(&mut self, path: Option<&str>);
    /// The burst is settled: what to say, if anything, and nothing kept.
    fn take(&mut self) -> Option<Self::Said>;
    /// What to say at once when the watch is lost or back.
    fn lost(&mut self) -> Self::Said;
}

/// What a root's burst says: the folders whose entries or files changed (`""` the root), or
/// `None` when too much changed to say; and whether the repository changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The folders, sorted as JavaScript sorts strings; `None`: read again what is open.
    pub dirs: Option<Vec<String>>,
    /// Something under `.git` changed (other than its objects and subtree cache).
    pub git: bool,
}

/// "Read again what is open, and the repository."
const COARSE: Change = Change {
    dirs: None,
    git: true,
};

/// Where a changed path counts: its folder; inside `.git` only as the repository changing (its
/// objects and subtree cache not even that: a commit changes `HEAD`, the index or a ref too);
/// Mercurial's store not at all; inside a package of `node_modules` not at all, as installs write
/// thousands of files nobody has open.
fn place(path: &str) -> (Option<&str>, bool) {
    let mut parts = path.split('/');
    let (first, second) = (parts.next(), parts.next());
    if first == Some(".git") {
        return (None, !matches!(second, Some("objects" | "subtree-cache")));
    }
    if first == Some(".hg") && second == Some("store") {
        return (None, false);
    }
    let mut parts = path.split('/');
    if parts.any(|part| part == "node_modules") && parts.nth(1).is_some() {
        return (None, false);
    }
    (Some(folder_of(path)), false)
}

/// A root's paths folded into their folders.
#[derive(Debug, Default)]
pub(crate) struct Folders {
    dirs: BTreeSet<String>,
    git: bool,
    coarse: bool,
    events: usize,
}

impl Fold for Folders {
    type Said = Change;
    const LOST_CLEARS: bool = false;

    fn seen(&mut self, path: Option<&str>) {
        self.events = self.events.saturating_add(1);
        match path {
            Some(_) if self.coarse => {}
            Some(path) if self.events <= MOST_EVENTS => {
                let (dir, git) = place(path);
                if let Some(dir) = dir.filter(|dir| !self.dirs.contains(*dir)) {
                    self.dirs.insert(dir.to_owned());
                }
                self.git |= git;
                if self.dirs.len() > MOST_DIRS {
                    self.coarse = true;
                }
            }
            Some(_) | None => self.coarse = true,
        }
    }

    fn take(&mut self) -> Option<Change> {
        let coarse = std::mem::take(&mut self.coarse);
        self.events = 0;
        let git = std::mem::take(&mut self.git);
        let dirs = std::mem::take(&mut self.dirs);
        if !coarse && dirs.is_empty() && !git {
            return None;
        }
        let dirs = (!coarse).then(|| {
            let mut dirs: Vec<String> = dirs.into_iter().collect();
            dirs.sort_by(|a, b| cmp16(a, b));
            dirs
        });
        Some(Change {
            dirs,
            git: git || coarse,
        })
    }

    fn lost(&mut self) -> Change {
        COARSE
    }
}

/// A harness folder's changed names, kept as the machine said them, each once, in the order they
/// first came (not folded into folders: the core tells one session file from another).
#[derive(Debug, Default)]
pub(crate) struct Names {
    order: Vec<String>,
    known: HashSet<String>,
    unknown: bool,
}

impl Fold for Names {
    type Said = Option<Vec<String>>;
    const LOST_CLEARS: bool = true;

    fn seen(&mut self, path: Option<&str>) {
        let fits =
            |names: &Self, name: &str| names.known.contains(name) || names.known.len() < MOST_NAMES;
        match path {
            Some(name) if fits(self, name) => {
                if !self.unknown && self.known.insert(name.to_owned()) {
                    self.order.push(name.to_owned());
                }
            }
            Some(_) | None => {
                self.unknown = true;
                self.order.clear();
                self.known.clear();
            }
        }
    }

    fn take(&mut self) -> Option<Option<Vec<String>>> {
        self.known.clear();
        let names = std::mem::take(&mut self.order);
        Some((!std::mem::take(&mut self.unknown)).then_some(names))
    }

    fn lost(&mut self) -> Option<Vec<String>> {
        self.order.clear();
        self.known.clear();
        self.unknown = false;
        None
    }
}
