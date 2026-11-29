//! Entries in the order they were last put or touched, the oldest first: the order the prompt keys
//! and the held sessions are dropped in, bounded by a count (S6), never by a timer. Ordered maps
//! only (no hashing order, `iter_over_hash_type`), so a run replays.

use std::collections::BTreeMap;

/// Values by key, in the order each was last put or touched.
#[derive(Debug, Clone)]
pub(crate) struct Lru<K: Ord + Clone, V> {
    by_key: BTreeMap<K, (u64, V)>,
    order: BTreeMap<u64, K>,
    next: u64,
}

impl<K: Ord + Clone, V> Default for Lru<K, V> {
    fn default() -> Self {
        Self {
            by_key: BTreeMap::new(),
            order: BTreeMap::new(),
            next: 0,
        }
    }
}

impl<K: Ord + Clone, V> Lru<K, V> {
    /// How many are kept.
    pub(crate) fn len(&self) -> usize {
        self.by_key.len()
    }

    pub(crate) fn get(&self, key: &K) -> Option<&V> {
        self.by_key.get(key).map(|(_, value)| value)
    }

    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.by_key.get_mut(key).map(|(_, value)| value)
    }

    pub(crate) fn contains(&self, key: &K) -> bool {
        self.by_key.contains_key(key)
    }

    /// Puts `value` under `key` as the newest, in place of any before.
    pub(crate) fn put(&mut self, key: K, value: V) {
        self.remove(&key);
        let stamp = self.stamp();
        self.order.insert(stamp, key.clone());
        self.by_key.insert(key, (stamp, value));
    }

    /// Makes `key` the newest, if it is kept; whether it is.
    pub(crate) fn touch(&mut self, key: &K) -> bool {
        let stamp = self.stamp();
        let Some((was, _)) = self.by_key.get_mut(key) else {
            return false;
        };
        let before = std::mem::replace(was, stamp);
        self.order.remove(&before);
        self.order.insert(stamp, key.clone());
        true
    }

    pub(crate) fn remove(&mut self, key: &K) -> Option<V> {
        let (stamp, value) = self.by_key.remove(key)?;
        self.order.remove(&stamp);
        Some(value)
    }

    /// Takes the oldest out.
    pub(crate) fn pop_oldest(&mut self) -> Option<(K, V)> {
        let (_, key) = self.order.pop_first()?;
        let (_, value) = self.by_key.remove(&key)?;
        Some((key, value))
    }

    /// Takes the oldest out while more than `most` are kept; what was taken, oldest first.
    pub(crate) fn bound(&mut self, most: usize) -> Vec<(K, V)> {
        let mut gone = Vec::new();
        while self.len() > most {
            match self.pop_oldest() {
                Some(entry) => gone.push(entry),
                None => break,
            }
        }
        gone
    }

    /// The keys, oldest first.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &K> {
        self.order.values()
    }

    fn stamp(&mut self) -> u64 {
        self.next = self.next.saturating_add(1);
        self.next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_untouched_goes_first() {
        let mut lru = Lru::default();
        for key in ["a", "b", "c"] {
            lru.put(key, ());
        }
        assert!(lru.touch(&"a"));
        assert_eq!(lru.bound(2), vec![("b", ())]);
        assert_eq!(lru.keys().copied().collect::<Vec<_>>(), ["c", "a"]);
        lru.put("c", ());
        assert_eq!(lru.keys().copied().collect::<Vec<_>>(), ["a", "c"]);
        assert!(!lru.touch(&"z"));
    }
}
