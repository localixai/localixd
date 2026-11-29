//! Reads of the machine that may never answer (a folder behind a macOS permission prompt nobody
//! can see under launchd, a network mount gone away): each wait is given up on at its due
//! moment, so a stuck
//! path holds only the calls that wait on it, never the daemon; and a read of a key still in
//! flight is joined, never asked again, so a path that never answers holds one read at most
//! however often it is asked. Once it answers, the next ask reads afresh.
//!
//! The reads themselves are the file system adapter's (each off the async threads); this is the
//! table of what is in flight and who waits until when, as due moments the shell arms one timer
//! for (E5).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use localixd_contracts::time::Now;

/// How long one read of a file or folder may take; past it, the path is taken as unreadable.
pub const READ_DEADLINE: Duration = Duration::from_millis(2000);

/// One wait on a read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WaitId(u64);

/// The reads in flight, by what they read (`K`), and the waits on them (`W`, what a wait is to
/// the caller: its reply).
#[derive(Debug)]
pub struct Reads<K, W> {
    flights: BTreeMap<K, Vec<(WaitId, Now, W)>>,
    dues: BTreeSet<(Now, WaitId)>,
    keys: BTreeMap<WaitId, K>,
    waits: u64,
}

impl<K: Ord + Clone, W> Default for Reads<K, W> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Ord + Clone, W> Reads<K, W> {
    /// Nothing in flight.
    #[must_use]
    pub fn new() -> Self {
        Self {
            flights: BTreeMap::new(),
            dues: BTreeSet::new(),
            keys: BTreeMap::new(),
            waits: 0,
        }
    }

    /// `waiter` waits from `now` on a read of `key`, until the read answers or
    /// [`READ_DEADLINE`] passes. True when no read of `key` is in flight: the caller starts one
    /// and gives its answer to [`Reads::answered`].
    pub fn ask(&mut self, now: Now, key: K, waiter: W) -> bool {
        self.waits = self.waits.saturating_add(1);
        let id = WaitId(self.waits);
        let due = now.after(READ_DEADLINE);
        self.dues.insert((due, id));
        self.keys.insert(id, key.clone());
        let start = !self.flights.contains_key(&key);
        self.flights.entry(key).or_default().push((id, due, waiter));
        start
    }

    /// The read of `key` answered: the waits still on it, in the order they asked. The next ask
    /// of `key` reads afresh.
    pub fn answered(&mut self, key: &K) -> Vec<W> {
        let waiting = self.flights.remove(key).unwrap_or_default();
        waiting
            .into_iter()
            .map(|(id, due, waiter)| {
                self.keys.remove(&id);
                self.dues.remove(&(due, id));
                waiter
            })
            .collect()
    }

    /// The earliest moment a wait is given up on.
    #[must_use]
    pub fn next_due(&self) -> Option<Now> {
        self.dues.first().map(|&(at, _)| at)
    }

    /// Every wait due by `now`, given up on: pushed onto `late` with its key, to be answered as
    /// unreadable. Its read stays in flight, so a later ask of the key joins it.
    pub fn on_due(&mut self, now: Now, late: &mut Vec<(K, W)>) {
        while let Some(&(at, id)) = self.dues.first() {
            if at > now {
                return;
            }
            self.dues.pop_first();
            let Some(key) = self.keys.remove(&id) else {
                continue;
            };
            let Some(waiting) = self.flights.get_mut(&key) else {
                continue;
            };
            if let Some(at) = waiting.iter().position(|(wait, _, _)| *wait == id) {
                let (_, _, waiter) = waiting.remove(at);
                late.push((key, waiter));
            }
        }
    }

    /// Whether a read of `key` is in flight.
    #[must_use]
    pub fn in_flight(&self, key: &K) -> bool {
        self.flights.contains_key(key)
    }
}
