//! The daemon's own sessions, applied as they change: made (or moved to another harness), a turn's
//! edges (an edge that leaves the state as it was is never told: the sessions raise edges only), a
//! title the harness gave, deleted. Each change stamps the session's moment and tells it; their writes to the harness's
//! files read nothing while a turn runs and for [`OWN_WRITES_MS`] after it ends.
//!
//! A session made enters the list at its first turn, not at its making (a product rule of the
//! list, D5: the harness keeps nothing of a session never prompted). Until then it is held apart,
//! changed quietly, and a deletion of it is told to nobody; its first turn lists it and tells
//! `created` with that moment. One already listed stays listed when it moves to another harness.

use std::time::Duration;

use localixd_contracts::ext::sessions::SessionOp;
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::meta::TurnState;
use localixd_contracts::time::Now;

use super::changes::Where;
use super::rows::Row;
use super::{Event, Index, Turn, stamp};
use crate::{World, machine, sessions};

/// How long after the daemon's turn in a session ended a change to that session's file is taken
/// as its own: the harness's last writes of a turn are said by the watch at most a second after
/// they happen, with room to spare.
pub const OWN_WRITES_MS: u64 = 3_000;

impl Index {
    /// What the sessions raised.
    pub(crate) fn own_event(&mut self, world: &mut World, event: &sessions::Event) {
        match event {
            sessions::Event::Created {
                session,
                harness,
                harness_session,
                cwd,
            } => {
                self.live.insert(session.clone());
                self.made(world, session, harness, harness_session, cwd);
                world.emit(machine::Event::Index(Event::Listed(session.clone())));
            }
            sessions::Event::Turned { session, state, at } => {
                let own_until = match state {
                    TurnState::Idle => Some(at.after(Duration::from_millis(OWN_WRITES_MS))),
                    TurnState::Running | TurnState::Waiting => None,
                };
                self.own.insert(session.clone(), own_until);
                let since = world.wall();
                self.turns.insert(
                    session.clone(),
                    Turn {
                        state: *state,
                        since,
                    },
                );
                if *state != TurnState::Idle
                    && let Some(row) = self.unturned.remove(session)
                {
                    return self.first_turn(world, row);
                }
                self.restamp(world, session, |_| {});
            }
            sessions::Event::Titled { session, title } => {
                let title = title.clone();
                self.restamp(world, session, |row| row.title = Some(title));
                world.emit(machine::Event::Index(Event::Retitled(session.clone())));
            }
            sessions::Event::Deleted {
                session,
                harness,
                harness_session,
                cwd,
            } => self.deleted(world, session, harness, harness_session, cwd),
        }
    }

    /// A session the sessions made: its row as they say it. One listed is told now; one with no
    /// turn yet is held out of the list until its first.
    fn made(
        &mut self,
        world: &mut World,
        session: &SessionId,
        harness: &HarnessId,
        harness_session: &str,
        cwd: &str,
    ) {
        let listed = self.rows.get(session).is_some();
        let before = self
            .rows
            .get(session)
            .or_else(|| self.unturned.get(session))
            .cloned();
        // Moved to another harness: a read under way must not bring the one it left back.
        if let Some(before) = &before
            && let Some(left) = &before.harness_session
            && (&before.harness, left.as_str()) != (harness, harness_session)
        {
            self.tombstone(&before.harness, left);
        }
        let same = before.as_ref().filter(|before| &before.harness == harness);
        let added = match same {
            Some(before) => before.added,
            None => self.changes(world).seq().saturating_add(1),
        };
        let row = Row {
            id: session.clone(),
            harness: harness.clone(),
            harness_session: Some(harness_session.to_owned()),
            cwd: cwd.to_owned(),
            title: same.and_then(|before| before.title.clone()),
            person_title: same.and_then(|before| before.person_title.clone()),
            updated_at: stamp(world),
            heard: same.and_then(|before| before.heard.clone()),
            added,
        };
        if !listed {
            self.unturned.insert(session.clone(), row);
            return;
        }
        self.rows.put(row);
        self.tell_row(world, session, SessionOp::Updated);
    }

    /// A made session's first turn began: it enters the list now, told `created` with this
    /// moment. A harness's read that listed it meanwhile holds it already: then it is restamped.
    fn first_turn(&mut self, world: &mut World, mut row: Row) {
        let id = row.id.clone();
        if self.rows.get(&id).is_some() {
            return self.restamp(world, &id, |_| {});
        }
        row.updated_at = stamp(world);
        row.added = self.changes(world).seq().saturating_add(1);
        self.rows.put(row);
        self.tell_row(world, &id, SessionOp::Created);
    }

    /// Something a list shows of a session the index holds changed: its moment is now.
    pub(super) fn restamp(
        &mut self,
        world: &mut World,
        session: &SessionId,
        change: impl FnOnce(&mut Row),
    ) {
        let now = stamp(world);
        if let Some(row) = self.unturned.get_mut(session) {
            change(row);
            row.updated_at = now;
            return;
        }
        if self.rows.get(session).is_none() {
            return;
        }
        self.rows.update(session, |row| {
            change(row);
            row.updated_at = now;
        });
        self.tell_row(world, session, SessionOp::Updated);
    }

    /// The session is gone; a read under way must not bring it back. One never listed (made, no
    /// turn) is told to nobody: no client heard of it.
    fn deleted(
        &mut self,
        world: &mut World,
        session: &SessionId,
        harness: &HarnessId,
        harness_session: &str,
        cwd: &str,
    ) {
        let unheard = self.unturned.remove(session).is_some() && self.rows.get(session).is_none();
        self.live.remove(session);
        self.own.remove(session);
        self.turns.remove(session);
        self.outside.remove(session);
        self.tombstone(harness, harness_session);
        self.rows.remove(session);
        if unheard {
            return;
        }
        let at = Where {
            folder: cwd.to_owned(),
            harness: harness.clone(),
        };
        self.tell(world, at, SessionOp::Deleted, session.clone(), None);
    }

    /// Whether something of the daemon's own runs in the session, or ran a moment ago: a change
    /// to its files now is the daemon's own, which it tells itself at the turn's edges.
    pub(crate) fn own_now(&self, now: Now, id: &SessionId) -> bool {
        self.own
            .get(id)
            .is_some_and(|until| until.is_none_or(|until| now <= until))
    }
}
