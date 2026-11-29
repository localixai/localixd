//! The files a write is running on, so a write never overlaps another of the same file: the core
//! sends one write of a file at a time and the next once the last is answered, but a write past
//! `CHANGE_DEADLINE` is answered while it still runs on its blocking thread. The hold lasts until
//! the write really ends, and the next is let run only then. Kept by the listings' task (P2),
//! which has one [`Holds`] and grants each in the order asked.

use std::collections::{BTreeMap, VecDeque, btree_map::Entry};

use tokio::sync::oneshot;

/// A file by its root and its path in it, as the core keys its writes.
pub(super) type Key = (String, String);

/// A write that asks to run: told on `granted` when it may, and `ended` once it has (its sender
/// dropped when the work's closure ends, past its deadline or not, or never ran).
#[derive(Debug)]
pub(super) struct Waiter {
    pub(super) ended: oneshot::Receiver<()>,
    pub(super) granted: oneshot::Sender<()>,
}

/// Which files are held, each with the writes waiting for it in order.
#[derive(Debug)]
pub(super) struct Holds<W>(BTreeMap<Key, VecDeque<W>>);

impl<W> Default for Holds<W> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<W> Holds<W> {
    /// `waiter` asks for `key`: given back when it may run now, else kept until the file's
    /// writes before it have ended.
    pub(super) fn hold(&mut self, key: Key, waiter: W) -> Option<W> {
        match self.0.entry(key) {
            Entry::Vacant(free) => {
                free.insert(VecDeque::new());
                Some(waiter)
            }
            Entry::Occupied(mut held) => {
                held.get_mut().push_back(waiter);
                None
            }
        }
    }

    /// The write on `key` ended: the next one of that file to run, if any; the file is free
    /// when none waits.
    pub(super) fn released(&mut self, key: &Key) -> Option<W> {
        let waiting = self.0.get_mut(key)?;
        let next = waiting.pop_front();
        if next.is_none() {
            self.0.remove(key);
        }
        next
    }
}

/// A file held for a write: dropped when the write's work has ended.
#[derive(Debug)]
#[must_use = "the file is let go when this is dropped"]
pub(super) struct Held {
    /// Dropped with this: the task hears the write ended.
    pub(super) _ended: oneshot::Sender<()>,
}

#[cfg(test)]
mod tests {
    use super::Holds;

    fn key(path: &str) -> (String, String) {
        ("/work".to_owned(), path.to_owned())
    }

    #[test]
    fn each_file_runs_its_writes_one_at_a_time_in_the_order_asked() {
        let mut holds = Holds::default();
        assert_eq!(holds.hold(key("a"), 1), Some(1));
        assert_eq!(holds.hold(key("a"), 2), None);
        assert_eq!(holds.hold(key("b"), 3), Some(3));
        assert_eq!(holds.hold(key("a"), 4), None);
        assert_eq!(holds.released(&key("a")), Some(2));
        assert_eq!(holds.released(&key("a")), Some(4));
        assert_eq!(holds.released(&key("a")), None);
        assert_eq!(holds.hold(key("a"), 5), Some(5));
    }
}
