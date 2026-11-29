//! What the machine's watches report, and the due moments, for [`Watches`].

use std::path::Path;

use localixd_contracts::time::Now;

use super::{Effect, Owner, WatchId, Watches, changed, next_id, relative};

impl<L: Ord + Clone> Watches<L> {
    /// The machine watch `id` saw `path` (absolute, as the watch reported it) change at `now`;
    /// `None` for an event that names nothing (the system dropped what it could not keep).
    pub fn seen(&mut self, now: Now, id: WatchId, path: Option<&Path>) {
        match self.owners.get(&id) {
            Some(Owner::Root(root)) => {
                if let Some(shared) = self.roots.get_mut(root) {
                    let watched = &mut shared.watched;
                    let path = path.and_then(|path| relative(&watched.root, path));
                    watched.seen(now, path.as_deref());
                }
            }
            Some(Owner::Names(key)) => {
                if let Some(watched) = self.names.get_mut(key) {
                    let path = path.and_then(|path| relative(&watched.root, path));
                    watched.seen(now, path.as_deref());
                }
            }
            None => {}
        }
    }

    /// The machine watch `id` is up.
    pub fn opened(&mut self, id: WatchId, out: &mut Vec<Effect<L>>) {
        match self.owners.get(&id) {
            Some(Owner::Root(root)) => {
                let root = root.clone();
                if let Some(back) = self
                    .roots
                    .get_mut(&root)
                    .and_then(|shared| shared.watched.opened(id))
                {
                    out.push(Effect::Changed(changed(&root, back)));
                }
            }
            Some(&Owner::Names(key)) => {
                if let Some(names) = self.names.get_mut(&key).and_then(|w| w.opened(id)) {
                    out.push(Effect::Names { key, names });
                }
            }
            None => {}
        }
    }

    /// The machine watch `id` failed at `now`, or could not be opened: what changed from then
    /// on is not seen, so "read again" is said at once and the watch is opened again later.
    pub fn failed(&mut self, now: Now, id: WatchId, out: &mut Vec<Effect<L>>) {
        let Some(owner) = self.owners.remove(&id) else {
            return;
        };
        out.push(Effect::Close { id });
        match owner {
            Owner::Root(root) => {
                if let Some(lost) = self
                    .roots
                    .get_mut(&root)
                    .and_then(|shared| shared.watched.failed(now, id))
                {
                    out.push(Effect::Changed(changed(&root, lost)));
                }
            }
            Owner::Names(key) => {
                if let Some(names) = self.names.get_mut(&key).and_then(|w| w.failed(now, id)) {
                    out.push(Effect::Names { key, names });
                }
            }
        }
    }

    /// The earliest moment a watch has something to do: a burst to say, a watch to open again.
    /// One pass over the watches, at most [`super::MOST_ROOTS`] roots and the few harness
    /// folders a daemon follows.
    #[must_use]
    pub fn next_due(&self) -> Option<Now> {
        let roots = self
            .roots
            .values()
            .filter_map(|shared| shared.watched.due());
        let names = self.names.values().filter_map(super::watched::Watched::due);
        roots.chain(names).min()
    }

    /// Everything due by `now`: each settled burst said, each failed watch asked to open again.
    pub fn on_due(&mut self, now: Now, out: &mut Vec<Effect<L>>) {
        let mut reopened = Vec::new();
        for (root, shared) in &mut self.roots {
            if let Some(change) = shared.watched.settle(now) {
                out.push(Effect::Changed(changed(root, change)));
            }
            if let Some(id) = shared.watched.reopen(now, || next_id(&mut self.ids)) {
                reopened.push((id, Owner::Root(root.clone()), shared.watched.root.clone()));
            }
        }
        for (&key, watched) in &mut self.names {
            if let Some(names) = watched.settle(now) {
                out.push(Effect::Names { key, names });
            }
            if let Some(id) = watched.reopen(now, || next_id(&mut self.ids)) {
                reopened.push((id, Owner::Names(key), watched.root.clone()));
            }
        }
        for (id, owner, root) in reopened {
            self.owners.insert(id, owner);
            out.push(Effect::Open { id, root });
        }
    }
}
