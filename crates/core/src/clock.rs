//! Due moments (E5): every wait the core keeps (a deadline on a harness, a quiet period, an idle
//! stop, a reset time) is one entry here, keyed by what is due, and only the earliest is ever
//! armed by the shell. An entry is armed by an event and disarmed by one; nothing re-arms itself
//! to look again.

use localixd_contracts::time::Now;
use std::collections::{BTreeMap, BTreeSet};

/// What is due, and when: each key at most once, ordered by moment so the next is the first.
#[derive(Debug)]
pub struct Deadlines<K: Ord + Clone> {
    by_moment: BTreeSet<(Now, K)>,
    by_key: BTreeMap<K, Now>,
}

impl<K: Ord + Clone> Default for Deadlines<K> {
    fn default() -> Self {
        Self {
            by_moment: BTreeSet::new(),
            by_key: BTreeMap::new(),
        }
    }
}

impl<K: Ord + Clone> Deadlines<K> {
    /// Keeps `key` due at `at`, in place of any moment it was due at before.
    pub fn arm(&mut self, at: Now, key: K) {
        if let Some(before) = self.by_key.insert(key.clone(), at) {
            self.by_moment.remove(&(before, key.clone()));
        }
        self.by_moment.insert((at, key));
    }

    /// Forgets `key`; whether it was due.
    pub fn disarm(&mut self, key: &K) -> bool {
        self.by_key.remove(key).is_some_and(|at| {
            self.by_moment
                .retain(|(moment, due)| !(*moment == at && due == key));
            true
        })
    }

    /// The earliest moment still due.
    #[must_use]
    pub fn next(&self) -> Option<Now> {
        self.by_moment.first().map(|(at, _)| *at)
    }

    /// When `key` is due, if it is.
    #[must_use]
    pub fn when(&self, key: &K) -> Option<Now> {
        self.by_key.get(key).copied()
    }

    /// Takes the earliest key due at or before `now`, if any: called until it gives none, so
    /// what one due key arms for the same moment is taken in the same pass.
    pub fn take_due(&mut self, now: Now) -> Option<K> {
        let first = self
            .by_moment
            .first()
            .filter(|(at, _)| *at <= now)
            .cloned()?;
        self.by_moment.remove(&first);
        self.by_key.remove(&first.1);
        Some(first.1)
    }

    /// How many keys are due.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    /// Whether nothing is due.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn only_moments_still_ahead_stay_due() {
        let mut deadlines = Deadlines::default();
        for at in [30, 10, 20] {
            deadlines.arm(Now::from_millis(at), at);
        }
        assert_eq!(deadlines.next(), Some(Now::from_millis(10)));
        let mut taken = Vec::new();
        while let Some(key) = deadlines.take_due(Now::from_millis(20)) {
            taken.push(key);
        }
        assert_eq!(taken, [10, 20]);
        assert_eq!(deadlines.next(), Some(Now::from_millis(30)));
    }

    #[test]
    fn arming_a_key_again_moves_it() {
        let mut deadlines = Deadlines::default();
        deadlines.arm(Now::from_millis(10), "idle");
        deadlines.arm(Now::from_millis(50), "idle");
        assert_eq!(deadlines.len(), 1);
        assert_eq!(deadlines.take_due(Now::from_millis(10)), None);
        assert!(deadlines.disarm(&"idle"));
        assert!(!deadlines.disarm(&"idle"));
        assert!(deadlines.is_empty());
    }

    #[derive(Debug, Clone)]
    enum Op {
        Arm(u8, u16),
        Disarm(u8),
        Take(u16),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            (0..8_u8, 0..500_u16).prop_map(|(key, at)| Op::Arm(key, at)),
            (0..8_u8).prop_map(Op::Disarm),
            (0..500_u16).prop_map(Op::Take),
        ]
    }

    proptest! {
        /// The deadlines agree with the model of them, a map from key to moment: what is next,
        /// and what a pass takes, in the order of moment then key (V1).
        #[test]
        fn deadlines_follow_a_map_of_moments(ops in proptest::collection::vec(op(), 0..64)) {
            let mut deadlines = Deadlines::default();
            let mut model: BTreeMap<u8, u16> = BTreeMap::new();
            for op in ops {
                match op {
                    Op::Arm(key, at) => {
                        deadlines.arm(Now::from_millis(at.into()), key);
                        model.insert(key, at);
                    }
                    Op::Disarm(key) => {
                        prop_assert_eq!(deadlines.disarm(&key), model.remove(&key).is_some());
                    }
                    Op::Take(now) => {
                        let mut due: Vec<(u16, u8)> = model.iter().filter(|(_, at)| **at <= now).map(|(key, at)| (*at, *key)).collect();
                        due.sort_unstable();
                        let mut taken = Vec::new();
                        while let Some(key) = deadlines.take_due(Now::from_millis(now.into())) {
                            taken.push(key);
                        }
                        prop_assert_eq!(taken, due.iter().map(|(_, key)| *key).collect::<Vec<_>>());
                        model.retain(|_, at| *at > now);
                    }
                }
                prop_assert_eq!(deadlines.next(), model.values().min().map(|at| Now::from_millis((*at).into())));
                prop_assert_eq!(deadlines.len(), model.len());
            }
        }
    }
}
