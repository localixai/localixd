//! Which connection follows which root's files: one machine watch per root however many follow it
//! ([`WatchCall::FollowFiles`] when the first does, [`WatchCall::UnfollowFiles`] when the last
//! leaves), its changes sent to each follower still allowed `files.read` there at that moment, as
//! `_ai.localix/files/changed`. A connection that goes away stops following everything; a root the
//! shell let go to make room (`dropped`) is followed by nobody from then on.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::access::{AskTarget, Capability, Decision};
use localixd_contracts::ext::files::FilesChanged;
use localixd_contracts::ext::notifications::{FilesChangedNote, Notify};

use crate::access::{Need, decision_for};
use crate::io::WatchCall;
use crate::{ConnId, World};

/// The roots each connection follows.
#[derive(Debug, Default)]
pub(crate) struct Watches {
    by_conn: BTreeMap<ConnId, BTreeSet<String>>,
}

impl Watches {
    /// Whether anyone follows `root`.
    fn followed(&self, root: &str) -> bool {
        self.by_conn.values().any(|roots| roots.contains(root))
    }

    /// `conn` follows `root` (a real path) from now on; twice is once.
    pub(crate) fn follow(&mut self, world: &mut World, conn: ConnId, root: &str) {
        let first = !self.followed(root);
        let added = self
            .by_conn
            .entry(conn)
            .or_default()
            .insert(root.to_owned());
        if added && first {
            world.watch(WatchCall::FollowFiles {
                root: root.to_owned(),
            });
        }
    }

    /// `conn` follows `root` no more.
    pub(crate) fn unfollow(&mut self, world: &mut World, conn: ConnId, root: &str) {
        let removed = self
            .by_conn
            .get_mut(&conn)
            .is_some_and(|roots| roots.remove(root));
        if self.by_conn.get(&conn).is_some_and(BTreeSet::is_empty) {
            self.by_conn.remove(&conn);
        }
        if removed && !self.followed(root) {
            world.watch(WatchCall::UnfollowFiles {
                root: root.to_owned(),
            });
        }
    }

    /// The connection ended: every root it followed.
    pub(crate) fn left(&mut self, world: &mut World, conn: ConnId) {
        for root in self.by_conn.remove(&conn).unwrap_or_default() {
            if !self.followed(&root) {
                world.watch(WatchCall::UnfollowFiles { root });
            }
        }
    }

    /// The shell said a root changed: each follower allowed `files.read` there now is told; a
    /// root dropped is forgotten by every follower (they watch it again to follow it).
    pub(crate) fn changed(&mut self, world: &mut World, change: &FilesChanged) {
        let followers: Vec<ConnId> = self
            .by_conn
            .iter()
            .filter(|(_, roots)| roots.contains(&change.root))
            .map(|(conn, _)| *conn)
            .collect();
        if change.dropped == Some(true) {
            for conn in &followers {
                if let Some(roots) = self.by_conn.get_mut(conn) {
                    roots.remove(&change.root);
                }
            }
            self.by_conn.retain(|_, roots| !roots.is_empty());
        }
        let Ok(params) = world.serialized(change) else {
            return;
        };
        for conn in followers {
            if may_read(world, conn, &change.root) {
                world.notify(conn, FilesChangedNote::NAME, params.clone());
            }
        }
    }

    /// How many roots are followed, by anyone (tests).
    #[cfg(test)]
    pub(crate) fn roots(&self) -> usize {
        self.by_conn
            .values()
            .flatten()
            .collect::<BTreeSet<_>>()
            .len()
    }
}

/// Whether the connection's device may read `root`'s files now.
fn may_read(world: &World, conn: ConnId, root: &str) -> bool {
    let Some(peer) = world.peers().get(conn) else {
        return false;
    };
    let need = Need {
        capability: Capability::FilesRead,
        target: AskTarget {
            folder: Some(root.to_owned()),
            harness: None,
        },
    };
    decision_for(peer.grant(), &need, false) == Decision::Allow
}
