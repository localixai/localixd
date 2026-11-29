//! A map with a bound: past it, the entry put longest ago is forgotten (S6). Every map the
//! translator keeps is one of these, its bound a `const` named where it is used.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

/// Keys to values, at most `bound` of them; inserting past the bound evicts the oldest insert.
#[derive(Debug, Clone)]
pub(crate) struct Bounded<K, V> {
    bound: usize,
    /// Key → (its insert number, value).
    entries: BTreeMap<K, (u64, V)>,
    /// Insert number → key, oldest first.
    order: BTreeMap<u64, K>,
    next: u64,
}

impl<K: Ord + Clone, V> Bounded<K, V> {
    /// An empty map holding at most `bound` entries (at least one).
    pub(crate) const fn new(bound: usize) -> Self {
        Self {
            bound,
            entries: BTreeMap::new(),
            order: BTreeMap::new(),
            next: 0,
        }
    }

    /// Puts `value` at `key` as the newest entry; says whether an older entry was evicted.
    pub(crate) fn insert(&mut self, key: K, value: V) -> bool {
        if let Some((at, _)) = self.entries.remove(&key) {
            self.order.remove(&at);
        }
        let at = self.next;
        self.next = self.next.wrapping_add(1);
        self.order.insert(at, key.clone());
        self.entries.insert(key, (at, value));
        let mut evicted = false;
        while self.entries.len() > self.bound.max(1) {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            self.entries.remove(&oldest);
            evicted = true;
        }
        evicted
    }

    /// The value at `key`.
    pub(crate) fn get(&self, key: &K) -> Option<&V> {
        self.entries.get(key).map(|(_, value)| value)
    }

    /// Takes the value at `key` out.
    pub(crate) fn remove(&mut self, key: &K) -> Option<V> {
        let (at, value) = self.entries.remove(key)?;
        self.order.remove(&at);
        Some(value)
    }

    /// The value at `key`, made by `make` (and inserted as the newest) when there is none; says
    /// whether making it evicted an older entry.
    pub(crate) fn entry(&mut self, key: &K, make: impl FnOnce() -> V) -> (&mut V, bool) {
        let mut evicted = false;
        if !self.entries.contains_key(key) {
            while self.entries.len() >= self.bound.max(1) {
                let Some((_, oldest)) = self.order.pop_first() else {
                    break;
                };
                self.entries.remove(&oldest);
                evicted = true;
            }
        }
        match self.entries.entry(key.clone()) {
            Entry::Occupied(found) => (&mut found.into_mut().1, false),
            Entry::Vacant(free) => {
                let at = self.next;
                self.next = self.next.wrapping_add(1);
                self.order.insert(at, key.clone());
                (&mut free.insert((at, make())).1, evicted)
            }
        }
    }

    /// Takes out every entry `which` picks, in key order.
    pub(crate) fn take_where(&mut self, which: impl Fn(&K, &V) -> bool) -> Vec<(K, V)> {
        let keys: Vec<K> = self
            .entries
            .iter()
            .filter(|(key, (_, value))| which(key, value))
            .map(|(key, _)| key.clone())
            .collect();
        keys.into_iter()
            .filter_map(|key| self.remove(&key).map(|value| (key, value)))
            .collect()
    }

    /// How many entries there are.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::Bounded;

    #[test]
    fn the_oldest_insert_goes_first_past_the_bound() {
        let mut map = Bounded::new(2);
        assert!(!map.insert(1, 'a'));
        assert!(!map.insert(2, 'b'));
        assert!(
            !map.insert(1, 'c'),
            "a key put again is the newest, not a new entry"
        );
        assert!(map.insert(3, 'd'));
        assert_eq!(map.get(&2), None, "2 was the oldest");
        assert_eq!(map.get(&1), Some(&'c'));
        assert_eq!(map.len(), 2);
        assert_eq!(map.remove(&1), Some('c'));
        let (value, evicted) = map.entry(&4, || 'e');
        assert_eq!((*value, evicted), ('e', false));
    }
}
