//! The folders the harnesses are installed in, followed while a client listens: the folder of each
//! command found by its absolute path (an upgrade or an uninstall writes there), and every folder
//! of the daemon's `PATH` (an agent installed there), but the daemon's own. The first client to
//! listen checks the machine, for what came while nobody followed. Settled after each step from the pool and the peers, so a check that moved a command, or
//! the first or last client, changes what is followed then; a change heard there checks the machine
//! again (`check`), coalesced with a check running. By events alone: no quiet period is waited for,
//! as a check running takes the rest of a burst into the one after it.

use std::collections::BTreeSet;

use super::Host;
use crate::World;
use crate::io::WatchCall;

impl Host {
    /// After each step: the check due started when none runs, and the install folders followed
    /// as the pool and the peers say now.
    pub fn settle(&mut self, world: &mut World) {
        let wanted = self.wanted(world);
        // The first client to listen: what was installed while nobody did is found now.
        if self.places.is_empty() && !wanted.is_empty() {
            self.machine_check();
        }
        self.start_due(world);
        for place in self.places.difference(&wanted) {
            world.watch(WatchCall::UnfollowInstall {
                place: place.clone(),
            });
        }
        for place in wanted.difference(&self.places) {
            world.watch(WatchCall::FollowInstall {
                place: place.clone(),
            });
        }
        self.places = wanted;
    }

    /// The install folders to follow: none while no client listens.
    fn wanted(&self, world: &World) -> BTreeSet<String> {
        let listening = world.peers().iter().any(|(_, peer)| peer.initialized());
        if !listening {
            return BTreeSet::new();
        }
        let installed = (world.pool().entries().iter())
            .filter_map(|entry| place_of(entry.checked.command.as_deref()?));
        installed
            .chain(self.path.iter().cloned())
            .filter(|place| !self.own.as_deref().is_some_and(|own| within(place, own)))
            .collect()
    }

    /// The machine reported a change in an install folder or a `PATH` folder.
    pub(crate) fn installed(&mut self, place: &str) {
        if self.places.contains(place) {
            self.heard();
        }
    }
}

/// The folder a command found by its absolute path lives in; none for a bare name.
fn place_of(command: &str) -> Option<String> {
    let (folder, _) = command.rsplit_once('/')?;
    command
        .starts_with('/')
        .then(|| if folder.is_empty() { "/" } else { folder }.to_owned())
}

/// Whether `path` is `folder` or inside it.
fn within(path: &str, folder: &str) -> bool {
    path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/') || folder.ends_with('/'))
}

#[cfg(test)]
mod tests {
    use super::{place_of, within};

    #[test]
    fn a_command_by_its_absolute_path_is_followed_in_its_folder() {
        assert_eq!(place_of("/opt/bin/claude").as_deref(), Some("/opt/bin"));
        assert_eq!(place_of("/claude").as_deref(), Some("/"));
        assert_eq!(place_of("claude"), None);
        assert_eq!(place_of("bin/claude"), None);
        assert!(within("/home/a/.localixd/agents/x", "/home/a/.localixd"));
        assert!(!within("/home/a/.localixd-other", "/home/a/.localixd"));
    }
}
