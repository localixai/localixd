//! The roots followed for `_ai.localix/files/watch`, as the watches' task (`crate::watch`) keeps
//! them: one root watch of `localixd-files`'s `Watches` per root, and for a root inside a larger
//! repository (one that does not hold its own `.git`) the repository's git folder too, found from
//! the files alone ([`git_dir_above`]) and watched as a root of its own, shared by every root of
//! that repository. A change there that moves the repository (`moves_repository`) is said as each
//! such root's `{ dirs: [], git: true }`.
//!
//! Which connection follows which root is the core's: it asks a root once, and lets it go with
//! its last follower or when it is told the root was dropped.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use localixd_contracts::ext::files::FilesChanged;
use localixd_files::bounded::READ_DEADLINE;
use localixd_files::git_dir::{moves_repository, named_by};
use localixd_files::watch::{Effect, Watches};
use localixd_fs::git_dir::{DotGit, dot_git};

/// Who hears a watched folder's changes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Listener {
    /// The core, of this followed root: the folder watched.
    Root(String),
    /// The core, of this followed root: the folder watched is its repository's git folder.
    Git(String),
}

/// One root followed.
#[derive(Debug)]
struct Followed {
    /// Which follow it is: a git folder found for an earlier one is not watched.
    turn: u64,
    /// Its repository's git folder, once found and watched.
    git: Option<String>,
}

/// The roots followed.
#[derive(Debug, Default)]
pub struct Follows {
    roots: BTreeMap<String, Followed>,
    turns: u64,
}

impl Follows {
    /// Follows `root` (a real path); its turn, for the git folder looked for now, or `None` when
    /// it is followed already (twice is once).
    pub fn follow(
        &mut self,
        root: &str,
        watches: &mut Watches<Listener>,
        out: &mut Vec<Effect<Listener>>,
    ) -> Option<u64> {
        if self.roots.contains_key(root) {
            return None;
        }
        self.turns = self.turns.saturating_add(1);
        let turn = self.turns;
        self.roots
            .insert(root.to_owned(), Followed { turn, git: None });
        watches.watch(root, Listener::Root(root.to_owned()), out);
        Some(turn)
    }

    /// The git folder looked for at `turn` of `root`: watched, unless the root was let go (or
    /// followed again) meanwhile, or it has none above it.
    pub fn found(
        &mut self,
        root: &str,
        turn: u64,
        git: Option<String>,
        watches: &mut Watches<Listener>,
        out: &mut Vec<Effect<Listener>>,
    ) {
        let (Some(followed), Some(git)) = (self.roots.get_mut(root), git) else {
            return;
        };
        if followed.turn == turn {
            watches.watch(&git, Listener::Git(root.to_owned()), out);
            followed.git = Some(git);
        }
    }

    /// Stops following `root`, and its git folder with it.
    pub fn unfollow(
        &mut self,
        root: &str,
        watches: &mut Watches<Listener>,
        out: &mut Vec<Effect<Listener>>,
    ) {
        let Some(gone) = self.roots.remove(root) else {
            return;
        };
        watches.unwatch(root, &Listener::Root(root.to_owned()), out);
        if let Some(git) = gone.git {
            watches.unwatch(&git, &Listener::Git(root.to_owned()), out);
        }
    }

    /// What the core is told of `change`, a change under a watched folder: the change itself for
    /// the root watched, `{ dirs: [], git: true }` for each root whose git folder it is, when it
    /// moves the repository.
    #[must_use]
    pub fn changed(watches: &Watches<Listener>, change: &FilesChanged) -> Vec<FilesChanged> {
        let moved = moves_repository(change.dirs.as_deref());
        watches
            .listeners(&change.root)
            .filter_map(|listener| match listener {
                Listener::Root(root) => Some(FilesChanged {
                    root: root.clone(),
                    ..change.clone()
                }),
                Listener::Git(root) => moved.then(|| FilesChanged {
                    root: root.clone(),
                    dirs: Some(Vec::new()),
                    git: true,
                    dropped: None,
                }),
            })
            .collect()
    }

    /// A watched folder was dropped to make room: each root watched there is told it is followed
    /// no more (`{ dirs: null, git: false, dropped: true }`) and its git folder let go; a git
    /// folder dropped is only no longer watched, and nothing is said of it.
    pub fn dropped(
        &mut self,
        listeners: Vec<Listener>,
        watches: &mut Watches<Listener>,
        out: &mut Vec<Effect<Listener>>,
    ) -> Vec<FilesChanged> {
        let mut told = Vec::with_capacity(listeners.len());
        for listener in listeners {
            match listener {
                Listener::Root(root) => {
                    if let Some(git) = self.roots.remove(&root).and_then(|gone| gone.git) {
                        watches.unwatch(&git, &Listener::Git(root.clone()), out);
                    }
                    told.push(FilesChanged {
                        root,
                        dirs: None,
                        git: false,
                        dropped: Some(true),
                    });
                }
                Listener::Git(root) => {
                    if let Some(followed) = self.roots.get_mut(&root) {
                        followed.git = None;
                    }
                }
            }
        }
        told
    }
}

/// What `folder/.git` says the git folder is: itself when a folder, the one a worktree's file
/// names; a read past its deadline is taken as nothing there.
async fn git_dir_in(folder: &Path) -> Option<PathBuf> {
    let at = folder.to_path_buf();
    let read = localixd_fs::bounded(READ_DEADLINE, move || Ok(dot_git(&at))).await;
    match read.unwrap_or(DotGit::Absent) {
        DotGit::Folder(path) => Some(path),
        DotGit::File(text) => named_by(folder, &text),
        DotGit::Absent => None,
    }
}

/// The git folder of the repository `root` sits inside, when it is above the root
/// (`gitDirAbove`): the nearest folder above with a `.git` that names one. `None` when there is
/// no repository above.
pub async fn git_dir_above(root: &Path) -> Option<PathBuf> {
    let mut at = root.parent();
    while let Some(folder) = at {
        if let Some(found) = git_dir_in(folder).await {
            return Some(found);
        }
        at = folder.parent();
    }
    None
}

/// The git folder to watch with `root`: none when the root holds its own `.git` (its own watch
/// hears it) or is in no repository; else [`git_dir_above`], by its real path (the system's
/// watch names real paths) when it exists.
pub async fn git_dir_to_watch(root: String) -> Option<String> {
    let root = PathBuf::from(root);
    if git_dir_in(&root).await.is_some() {
        return None;
    }
    let found = git_dir_above(&root).await?;
    let given = found.clone();
    let real = localixd_fs::bounded(
        READ_DEADLINE,
        move || Ok(std::fs::canonicalize(&given).ok()),
    )
    .await;
    let path = real.ok().flatten().unwrap_or(found);
    Some(path.to_string_lossy().into_owned())
}
