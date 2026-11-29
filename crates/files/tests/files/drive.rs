//! [`Watches`] driven as the shell drives it, with the machine's watches stood in for: each
//! `Open` answered at once (refused while `refuse` is set), events delivered under the current
//! opening, and time moved by hand, every due moment met at its millisecond.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use localixd_contracts::ext::files::FilesChanged;
use localixd_contracts::time::Now;
use localixd_files::watch::{Effect, NamesKey, WatchId, Watches};

pub(crate) struct Drive {
    pub(crate) watches: Watches<u32>,
    pub(crate) now: u64,
    pub(crate) refuse: bool,
    /// Machine watches opened (not refused).
    pub(crate) opened: usize,
    /// The machine watch up for each folder.
    pub(crate) up: BTreeMap<PathBuf, WatchId>,
    /// What each listener heard, and when.
    pub(crate) heard: Vec<(u64, u32, FilesChanged)>,
    /// What each names ask was told, and when.
    pub(crate) names: Vec<(u64, NamesKey, Option<Vec<String>>)>,
    effects: Vec<Effect<u32>>,
}

impl Drive {
    pub(crate) fn new(most_roots: usize) -> Self {
        Self {
            watches: Watches::new(most_roots),
            now: 0,
            refuse: false,
            opened: 0,
            up: BTreeMap::new(),
            heard: Vec::new(),
            names: Vec::new(),
            effects: Vec::new(),
        }
    }

    fn at(&self) -> Now {
        Now::from_millis(self.now)
    }

    /// Carries out every effect, and those they lead to, in order.
    fn apply(&mut self) {
        while !self.effects.is_empty() {
            let effects = std::mem::take(&mut self.effects);
            for effect in effects {
                self.carry(effect);
            }
        }
    }

    fn carry(&mut self, effect: Effect<u32>) {
        let now = self.at();
        match effect {
            Effect::Open { id, .. } if self.refuse => {
                self.watches.failed(now, id, &mut self.effects);
            }
            Effect::Open { id, root } => {
                self.opened += 1;
                self.up.insert(root, id);
                self.watches.opened(id, &mut self.effects);
            }
            Effect::Close { id } => self.up.retain(|_, up| *up != id),
            Effect::Changed(change) => {
                let listeners: Vec<u32> = self.watches.listeners(&change.root).copied().collect();
                for listener in listeners {
                    self.heard.push((self.now, listener, change.clone()));
                }
            }
            Effect::Dropped { root, listeners } => {
                for listener in listeners {
                    let dropped = FilesChanged {
                        root: root.clone(),
                        dirs: None,
                        git: false,
                        dropped: Some(true),
                    };
                    self.heard.push((self.now, listener, dropped));
                }
            }
            Effect::Names { key, names } => self.names.push((self.now, key, names)),
        }
    }

    pub(crate) fn watch(&mut self, root: &str, listener: u32) {
        self.watches.watch(root, listener, &mut self.effects);
        self.apply();
    }

    pub(crate) fn unwatch(&mut self, root: &str, listener: u32) {
        self.watches.unwatch(root, &listener, &mut self.effects);
        self.apply();
    }

    pub(crate) fn watch_names(&mut self, root: &str) -> NamesKey {
        let key = self.watches.watch_names(root, &mut self.effects);
        self.apply();
        key
    }

    pub(crate) fn unwatch_names(&mut self, key: NamesKey) {
        self.watches.unwatch_names(key, &mut self.effects);
        self.apply();
    }

    /// The machine watch of `root` saw `path` (relative; `None`: an event naming nothing).
    /// Nothing when no watch of it is up, as a closed watch reports nothing.
    pub(crate) fn seen(&mut self, root: &str, path: Option<&str>) {
        let Some(&id) = self.up.get(Path::new(root)) else {
            return;
        };
        let absolute = path.map(|path| Path::new(root).join(path));
        self.watches.seen(self.at(), id, absolute.as_deref());
    }

    /// The machine watch of `root` fails.
    pub(crate) fn fail(&mut self, root: &str) {
        if let Some(&id) = self.up.get(Path::new(root)) {
            self.watches.failed(self.at(), id, &mut self.effects);
            self.apply();
        }
    }

    /// Time passes by `ms`; every due moment on the way is met when it comes.
    pub(crate) fn pass(&mut self, ms: u64) {
        let until = self.now + ms;
        while let Some(due) = self.watches.next_due() {
            let due = due.as_millis();
            assert!(
                due >= self.now,
                "a due moment in the past: {due} < {}",
                self.now
            );
            if due > until {
                break;
            }
            self.now = due;
            self.watches.on_due(self.at(), &mut self.effects);
            self.apply();
            let next = self.watches.next_due().map(Now::as_millis);
            assert!(next.is_none_or(|next| next > due), "on_due left {due} due");
        }
        self.now = until;
    }

    /// What `listener` heard, without when.
    pub(crate) fn heard_by(&self, listener: u32) -> Vec<FilesChanged> {
        self.heard
            .iter()
            .filter(|(_, by, _)| *by == listener)
            .map(|(_, _, change)| change.clone())
            .collect()
    }

    /// What the names asks were told, without when or which.
    pub(crate) fn told(&self) -> Vec<Option<Vec<String>>> {
        self.names
            .iter()
            .map(|(_, _, names)| names.clone())
            .collect()
    }
}
