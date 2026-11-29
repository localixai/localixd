//! Every session of every harness the daemon has read or made, by our id: what `session/list`
//! answers from with no harness asked. Derived from the harnesses' own lists and the daemon's own
//! lifecycle, held in memory only and erasable (D5): the agent's files stay the truth. Kept in list
//! order as it changes, so a page is a walk from its cursor, never a sort.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

use localixd_contracts::ids::{HarnessId, SessionId};

use super::listing::Key;

/// One session as the index holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    /// Our id (the store's), the list's key.
    pub(crate) id: SessionId,
    /// Its harness.
    pub(crate) harness: HarnessId,
    /// The harness's id for it; none for a session the daemon made until a list names it.
    pub(crate) harness_session: Option<String>,
    /// Its folder.
    pub(crate) cwd: String,
    /// The harness's title for it.
    pub(crate) title: Option<String>,
    /// The person's (`_ai.localix/session/rename`), kept by the store, over the harness's.
    pub(crate) person_title: Option<String>,
    /// ISO 8601: the harness's, or when the daemon last told a change of it.
    pub(crate) updated_at: String,
    /// `title\nupdatedAt` as the harness last listed it; none until it did.
    pub(crate) heard: Option<String>,
    /// The list's `seq` when the row was added: a whole read keeps rows added after it began.
    pub(crate) added: u64,
}

impl Row {
    pub(crate) fn key(&self) -> Key {
        Key {
            updated_at: self.updated_at.clone(),
            id: self.id.clone(),
        }
    }
}

/// The mark a harness's list entry leaves, to tell a moved entry from one read again.
pub(crate) fn mark_of(title: Option<&str>, updated_at: Option<&str>) -> String {
    format!("{}\n{}", title.unwrap_or(""), updated_at.unwrap_or(""))
}

/// The rows, by id, in list order, and by the harness's id for each.
#[derive(Debug, Default, Clone)]
pub(crate) struct Rows {
    by_id: BTreeMap<SessionId, Row>,
    order: BTreeSet<Key>,
    by_harness: BTreeMap<(HarnessId, String), SessionId>,
}

impl Rows {
    pub(crate) fn get(&self, id: &SessionId) -> Option<&Row> {
        self.by_id.get(id)
    }

    pub(crate) fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Our id of a harness session the index holds.
    pub(crate) fn find(&self, harness: &HarnessId, harness_session: &str) -> Option<&SessionId> {
        self.by_harness
            .get(&(harness.clone(), harness_session.to_owned()))
    }

    /// Adds the row, or replaces the one of its id.
    pub(crate) fn put(&mut self, row: Row) {
        self.remove(&row.id);
        self.order.insert(row.key());
        if let Some(harness_session) = &row.harness_session {
            self.by_harness.insert(
                (row.harness.clone(), harness_session.clone()),
                row.id.clone(),
            );
        }
        self.by_id.insert(row.id.clone(), row);
    }

    /// Changes a row in place, its place in the list kept true.
    pub(crate) fn update(&mut self, id: &SessionId, change: impl FnOnce(&mut Row)) {
        if let Some(mut row) = self.remove(id) {
            change(&mut row);
            self.put(row);
        }
    }

    pub(crate) fn remove(&mut self, id: &SessionId) -> Option<Row> {
        let row = self.by_id.remove(id)?;
        self.order.remove(&row.key());
        if let Some(harness_session) = &row.harness_session {
            self.by_harness
                .remove(&(row.harness.clone(), harness_session.clone()));
        }
        Some(row)
    }

    /// The ids of every row of a harness.
    pub(crate) fn in_harness(&self, harness: &HarnessId) -> Vec<SessionId> {
        self.by_id
            .values()
            .filter(|row| &row.harness == harness)
            .map(|row| row.id.clone())
            .collect()
    }

    /// Every row after `after` (from the newest when none), newest first.
    pub(crate) fn after<'rows>(
        &'rows self,
        after: Option<&Key>,
    ) -> impl Iterator<Item = (&'rows Key, &'rows Row)> + 'rows {
        let from = after.map_or(Bound::Unbounded, |key| Bound::Excluded(key.clone()));
        self.order
            .range((from, Bound::Unbounded))
            .filter_map(|key| self.by_id.get(&key.id).map(|row| (key, row)))
    }
}
