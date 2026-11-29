//! What the list tells, and to whom: every change to each connected client whose device may list
//! the session, decided exactly as `session/list` decides (`sessions.read`, the device's folders
//! and harnesses); a harness's first read ending, whole or failed, as
//! `_ai.localix/sessions/pending`, to each device that may list it.

use localixd_contracts::access::{AskTarget, Capability, Decision, DeviceGrant};
use localixd_contracts::ext::notifications::{Notify, SessionsChangedNote, SessionsPendingNote};
use localixd_contracts::ext::sessions::{SessionEntry, SessionOp, SessionsPending};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::meta::{HARNESS, HarnessMeta, MetaKey, TurnMeta, TurnState};
use localixd_contracts::wire::Meta;

use super::Index;
use super::changes::Where;
use super::rows::Row;
use crate::{ConnId, World};

/// Whether a device may list a session in this folder and harness.
pub(crate) fn may_list(grant: &DeviceGrant, folder: Option<&str>, harness: &HarnessId) -> bool {
    if grant.decisions.of(Capability::SessionsRead) == Decision::Deny {
        return false;
    }
    if grant.folders.is_none() && grant.harnesses.is_none() {
        return true;
    }
    let target = AskTarget {
        folder: folder.map(str::to_owned),
        harness: Some(harness.clone()),
    };
    grant.decide(Capability::SessionsRead, &target) != Decision::Deny
}

/// The harnesses that can run whose sessions a device may list: what its `session/list` covers.
pub(crate) fn listed(world: &World, grant: &DeviceGrant) -> Vec<HarnessId> {
    world
        .pool()
        .entries()
        .iter()
        .filter(|entry| entry.launch.is_some())
        .map(|entry| entry.summary.id.clone())
        .filter(|id| {
            grant
                .harnesses
                .as_ref()
                .is_none_or(|only| only.contains(id))
        })
        .collect()
}

/// The connections that hear the list: those that said `initialize`.
fn listeners(world: &World) -> Vec<(ConnId, DeviceGrant)> {
    world
        .peers()
        .iter()
        .filter(|(_, peer)| peer.initialized())
        .map(|(conn, peer)| (conn, peer.grant().clone()))
        .collect()
}

impl Index {
    /// Of the harnesses a device may list and a read may ask, those whose whole list is not read
    /// yet and whose last first read did not fail.
    pub(crate) fn pending_of(&self, world: &World, grant: &DeviceGrant) -> Vec<HarnessId> {
        self.readable(world, grant)
            .into_iter()
            .filter(|harness| {
                !self.built(harness)
                    && self
                        .reads
                        .get(harness)
                        .is_none_or(|reading| reading.failure.is_none())
            })
            .collect()
    }

    /// `ai.localix/turn` of a session, as a list shows it now.
    pub(crate) fn turn_of(&self, id: &SessionId) -> TurnMeta {
        if let Some(turn) = self.turns.get(id) {
            return TurnMeta {
                state: turn.state,
                since: turn.since.clone(),
            };
        }
        match self.outside.get(id) {
            Some(outside) => TurnMeta {
                state: TurnState::Running,
                since: outside.since.clone(),
            },
            None => TurnMeta {
                state: TurnState::Idle,
                since: None,
            },
        }
    }

    /// The session as `session/list` gives it: the person's title over the harness's.
    pub(crate) fn entry(&self, world: &World, row: &Row) -> SessionEntry {
        let name = world.pool().entry(&row.harness).map_or_else(
            || row.harness.as_str().to_owned(),
            |e| e.summary.name.clone(),
        );
        let harness = HarnessMeta {
            id: row.harness.clone(),
            name,
        };
        let mut meta = Meta::new();
        if let Ok(harness) = serde_json::to_value(harness) {
            meta.insert(HARNESS.to_owned(), harness);
        }
        if let Ok(turn) = serde_json::to_value(self.turn_of(&row.id)) {
            meta.insert(MetaKey::Turn.as_str().to_owned(), turn);
        }
        SessionEntry {
            session_id: row.id.clone(),
            cwd: row.cwd.clone(),
            title: row.person_title.clone().or_else(|| row.title.clone()),
            updated_at: Some(row.updated_at.clone()),
            meta: Some(meta),
        }
    }

    /// A row's change, told with the row as a list shows it now.
    pub(crate) fn tell_row(&mut self, world: &mut World, id: &SessionId, op: SessionOp) {
        let Some(row) = self.rows.get(id) else {
            return;
        };
        let at = Where {
            folder: row.cwd.clone(),
            harness: row.harness.clone(),
        };
        let entry = self.entry(world, row);
        self.tell(world, at, op, id.clone(), Some(entry));
    }

    /// A change numbered and sent to each listener whose device may list the session.
    pub(crate) fn tell(
        &mut self,
        world: &mut World,
        at: Where,
        op: SessionOp,
        id: SessionId,
        entry: Option<SessionEntry>,
    ) {
        let may = |grant: &DeviceGrant| may_list(grant, Some(&at.folder), &at.harness);
        let hearing: Vec<ConnId> = listeners(world)
            .into_iter()
            .filter(|(_, grant)| may(grant))
            .map(|(conn, _)| conn)
            .collect();
        let changed = self.changes(world).add(at, op, id, entry);
        if hearing.is_empty() {
            return;
        }
        let Ok(params) = world.serialized(&changed) else {
            return;
        };
        for conn in hearing {
            world.notify(conn, SessionsChangedNote::NAME, params.clone());
        }
    }

    /// The harness's first read ended, whole (after every change it told) or failed: each
    /// listener whose device may list it hears what of its list is still read, and which first
    /// reads failed.
    pub(crate) fn tell_pending(&mut self, world: &mut World, harness: &HarnessId) {
        let cursor = self.changes(world).cursor();
        for (conn, grant) in listeners(world) {
            if !may_list(&grant, None, harness) {
                continue;
            }
            let failed = self.failed_of(&grant);
            let pending = SessionsPending {
                cursor: cursor.clone(),
                pending: self.pending_of(world, &grant),
                failed: (!failed.is_empty()).then_some(failed),
            };
            if let Ok(params) = world.serialized(&pending) {
                world.notify(conn, SessionsPendingNote::NAME, params);
            }
        }
    }
}
