//! One page's entries into the index: a session met for the first time is added and told `created`;
//! one held, listed again with what a list shows of it moved, is told `updated`; and a list read to
//! its end drops what it no longer holds. A read for names touches only the sessions those names
//! are of.

use std::collections::BTreeSet;

use localixd_contracts::ext::sessions::SessionOp;
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::SessionRecord;
use serde::Deserialize;

use super::Index;
use super::reads::{Read, Want};
use super::rows::{Row, mark_of};
use crate::World;

/// One entry of a harness's `session/list` page.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Info {
    pub(crate) session_id: String,
    pub(crate) cwd: String,
    #[serde(default)]
    pub(crate) title: Option<String>,
    #[serde(default)]
    pub(crate) updated_at: Option<String>,
}

impl Index {
    /// One entry of a harness's list into the index; whether it told anything.
    pub(crate) fn visit(
        &mut self,
        world: &mut World,
        harness: &HarnessId,
        info: Info,
        record: Option<SessionRecord>,
        how: Visit,
    ) -> bool {
        let tombstoned = self
            .reads
            .get(harness)
            .is_some_and(|reading| reading.tombstones.contains(&info.session_id));
        let known = self.rows.find(harness, &info.session_id).cloned();
        let Some(id) = known.or_else(|| record.as_ref().map(|record| record.id.clone())) else {
            return false;
        };
        if tombstoned || self.own_now(world.now(), &id) {
            return false;
        }
        if self.rows.get(&id).is_some() {
            return self.moved(world, &id, &info, how);
        }
        let updated_at = info
            .updated_at
            .clone()
            .unwrap_or_else(|| super::stamp(world));
        let row = Row {
            id: id.clone(),
            harness: harness.clone(),
            heard: Some(mark_of(info.title.as_deref(), info.updated_at.as_deref())),
            harness_session: Some(info.session_id),
            cwd: info.cwd,
            title: info.title,
            person_title: record.and_then(|record| record.title),
            updated_at,
            added: self.changes(world).seq().saturating_add(1),
        };
        self.rows.put(row);
        // A made session the harness lists is kept by it: listed now, not at its first turn.
        self.unturned.remove(&id);
        self.told(
            world,
            &id,
            SessionOp::Created,
            how.named || (how.names && how.built),
        );
        true
    }

    /// A row the index holds, listed again: told when what a list shows of it moved.
    fn moved(&mut self, world: &mut World, id: &SessionId, info: &Info, how: Visit) -> bool {
        // A read for names leaves every session it was not told of as it is.
        if how.names && !how.named {
            return false;
        }
        let mark = mark_of(info.title.as_deref(), info.updated_at.as_deref());
        let before = self.rows.get(id).and_then(|row| row.heard.clone());
        let tells = before.as_ref() != Some(&mark) && (before.is_some() || how.named);
        self.rows.update(id, |row| {
            row.heard = Some(mark);
            row.harness_session = Some(info.session_id.clone());
            if tells {
                row.title = info.title.clone().or_else(|| row.title.take());
                if let Some(updated_at) = &info.updated_at {
                    row.updated_at.clone_from(updated_at);
                }
            }
        });
        if tells {
            self.told(world, id, SessionOp::Updated, how.named);
        }
        tells
    }

    /// The list was read to its end: what it no longer holds is gone. A whole read drops every
    /// row of the harness it did not list; a read for names, the rows those names were of. A live
    /// session, and a row added since the read began, stay: the daemon knows them better.
    pub(crate) fn unlisted(&mut self, world: &mut World, harness: &HarnessId, read: &Read) {
        let names = match &read.want {
            Want::Newest => return,
            Want::All => None,
            Want::Names(names) => Some(names),
        };
        for id in self.rows.in_harness(harness) {
            let Some(row) = self.rows.get(&id) else {
                continue;
            };
            let session = row.harness_session.as_deref();
            if session.is_some_and(|session| read.seen.contains(session))
                || row.added > read.start
                || self.live.contains(&id)
            {
                continue;
            }
            if let Some(names) = names
                && !session.is_some_and(|session| names.iter().any(|name| name.contains(session)))
            {
                continue;
            }
            self.drop_row(world, &id);
        }
    }
}

/// How one entry is read: named by an outside write, in a read for names, its harness read
/// whole once before.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Visit {
    pub(crate) named: bool,
    pub(crate) names: bool,
    pub(crate) built: bool,
}

/// Takes from `names` every name of this session's files; whether there was one.
pub(crate) fn found(names: &mut BTreeSet<String>, harness_session: &str) -> bool {
    let before = names.len();
    names.retain(|name| !name.contains(harness_session));
    names.len() != before
}
