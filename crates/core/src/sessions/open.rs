//! Opening a session for a client, one opening at a time per session: what else asks meanwhile
//! waits in the session's queue, so two clients loading one session each get its whole history, in
//! turn.
//!
//! 1. After its cursor, when the stream still holds every update since: those updates, then
//!    `replay_complete`; the harness is asked nothing but to have the session open.
//! 2. Else, with history asked for (or a cursor that could not be resumed, after a `gap` that
//!    says why): from the book when the harness holds the session open, the stream holds all of
//!    it and either a turn runs or its files are followed and say nothing changed; else the
//!    harness replays it to this client alone, the replay recorded as the next book.
//! 3. Else from now on, with the running turn from its start.

use localixd_contracts::acp::{Error, ReplayFrom, ResumeSessionRequest};
use localixd_contracts::ids::SessionId;
use localixd_contracts::store::SessionRecord;
use localixd_contracts::stream::{REPLAY_AFTER, REPLAY_TAIL, ReplayAfter, ReplayTail};
use serde_json::{Map, Value, json};

use super::book::Bounds;
use super::feed::JoinFrom;
use super::live::{How, Live, Work};
use super::{Sessions, Wait, Waiting};
use crate::effect::StoreCall;
use crate::machine::{self, Caller};
use crate::{ConnId, World};

/// Where a resume starts, from its `replayFrom`; any other type is refused, as ACP asks.
fn how_of(replay: Option<&ReplayFrom>) -> Result<How, Error> {
    let Some(replay) = replay else {
        return Ok(How::Now);
    };
    let other = match replay {
        ReplayFrom::Start(_) => return Ok(How::Start(None)),
        ReplayFrom::Other(other) => other,
        _ => return Err(refused("an unknown replayFrom")),
    };
    let mut fields: Map<String, Value> = other.fields.clone().into_iter().collect();
    fields.insert("type".to_owned(), other.type_.clone().into());
    let fields = Value::Object(fields);
    match other.type_.as_str() {
        REPLAY_TAIL => serde_json::from_value::<ReplayTail>(fields)
            .map(|tail| How::Start(Some(Bounds::of(tail.bounds))))
            .map_err(|_bad| refused(&other.type_)),
        REPLAY_AFTER => serde_json::from_value::<ReplayAfter>(fields)
            .map(|after| How::After(after.cursor, after.tail.map(Bounds::of)))
            .map_err(|_bad| refused(&other.type_)),
        _ => Err(refused(&other.type_)),
    }
}

fn refused(kind: &str) -> Error {
    Error::invalid_params()
        .data(json!({ "replayFrom": kind, "reason": "not a replayFrom this daemon takes" }))
}

impl Sessions {
    pub(super) fn resume(
        &mut self,
        world: &mut World,
        from: Caller,
        request: &ResumeSessionRequest,
    ) {
        let how = match how_of(request.replay_from.as_ref()) {
            Ok(how) => how,
            Err(error) => return world.answer(from.conn, from.req, Err(error)),
        };
        let id = super::ours(&request.session_id);
        if let Some(closed) = self.closed.get_mut(&from.conn) {
            closed.remove(&id);
        }
        // A session its harness keeps stays there (its picker offers that one alone); one with
        // no turn yet still offers every harness, however often it is opened (`moves.rs`).
        let cwd = request
            .cwd
            .clone()
            .into_inner()
            .to_string_lossy()
            .into_owned();
        let mcp = world
            .serialized(&request.mcp_servers)
            .unwrap_or_else(|_| json!([]));
        let work = Work::Open {
            from,
            how,
            cwd,
            mcp,
        };
        self.attach(world, id, work);
    }

    /// Makes the session live (from the store when it is not) and queues `work` for its opening.
    pub(super) fn attach(&mut self, world: &mut World, id: SessionId, work: Work) {
        if self.live.get(&id).is_none() {
            let waiting = Wait::Found {
                id: id.clone(),
                work: Box::new(work),
            };
            world.store(
                StoreCall::Get(id),
                machine::Waiting::Sessions(Waiting(waiting)),
            );
            return;
        }
        if let Some(live) = self.live.get_mut(&id) {
            self.held.used(&id, &live.harness);
            live.queue.push_back(work);
        }
        self.pump(world, &id);
    }

    /// The store's record of a session to open: live from it, or not found.
    pub(super) fn found(
        &mut self,
        world: &mut World,
        id: SessionId,
        work: Work,
        record: Option<SessionRecord>,
    ) {
        if self.live.get(&id).is_none() {
            let Some(record) = record else {
                let from = work.from();
                return world.answer(
                    from.conn,
                    from.req,
                    Err(Error::session_not_found(id.as_str().to_owned())),
                );
            };
            let mut live = Live::new(record.harness, record.harness_session, record.cwd);
            live.kept = record.kept;
            live.switchable = !record.kept;
            live.person_title = record.title;
            self.live.add(id.clone(), live);
        }
        self.attach(world, id, work);
    }

    /// Runs what waits for the session's opening or its move, one at a time.
    pub(super) fn pump(&mut self, world: &mut World, id: &SessionId) {
        while let Some(live) = self.live.get_mut(id)
            && !live.opening
            && !live.moving
            && let Some(work) = live.queue.pop_front()
        {
            self.bring(world, id, work);
        }
    }

    /// Brings a client into the session as it asked, or opens it in its harness first.
    fn bring(&mut self, world: &mut World, id: &SessionId, work: Work) {
        self.ensure_stream(world, id);
        let (open, running, turn_from) = match self.live.get(id) {
            Some(live) => (live.open, live.running, live.turn_from),
            None => return,
        };
        let Work::Open { from, how, .. } = &work else {
            if open {
                self.put_ready(world, id, work);
            } else {
                self.reopen(world, id, work, false);
            }
            return;
        };
        let (from, how) = (*from, how.clone());
        let resumed = match &how {
            How::After(cursor, _) => self.streams.get(id).map(|stream| stream.resume(cursor)),
            How::Now | How::Start(_) => None,
        };
        let tail = match &how {
            How::Start(tail) | How::After(_, tail) => *tail,
            How::Now => None,
        };
        match resumed {
            Some(Ok(seq)) if open => {
                self.join(
                    world,
                    id,
                    from.conn,
                    &JoinFrom::After {
                        after: seq,
                        replay_complete: true,
                        older: None,
                    },
                );
                self.answer_state(world, id, from);
            }
            Some(Ok(_)) => self.reopen(world, id, work, false),
            Some(Err(reason)) => {
                Self::tell_gap(world, from.conn, id, reason);
                self.with_history(world, id, work, tail);
            }
            None if how == How::Now && open => {
                let last = self.streams.get(id).map_or(0, super::stream::Stream::last);
                let start = turn_from.unwrap_or(last + 1).saturating_sub(1);
                let after = if running { start } else { last };
                self.join(
                    world,
                    id,
                    from.conn,
                    &JoinFrom::After {
                        after,
                        replay_complete: false,
                        older: None,
                    },
                );
                self.answer_state(world, id, from);
            }
            None if how == How::Now => self.reopen(world, id, work, false),
            None => self.with_history(world, id, work, tail),
        }
    }

    /// The history from the book when it may be given without the harness, else replayed.
    fn with_history(
        &mut self,
        world: &mut World,
        id: &SessionId,
        work: Work,
        tail: Option<Bounds>,
    ) {
        let from = work.from();
        let kept = self.live.get(id).is_some_and(|live| {
            live.open && (live.running || self.follows.contains(&live.harness))
        }) && self
            .streams
            .get(id)
            .is_some_and(super::stream::Stream::whole);
        if !kept {
            return self.reopen(world, id, work, true);
        }
        // An idle session's file is printed again first, when a print of it is kept.
        let running = self.live.get(id).is_some_and(|live| live.running);
        if !running && self.unchanged(world, id, work, tail).is_none() {
            return;
        }
        self.join_book(world, id, from.conn, tail);
        self.answer_state(world, id, from);
    }

    /// Joins a client with the book, whole or its tail, then the stream's updates after it.
    pub(super) fn join_book(
        &mut self,
        world: &mut World,
        id: &SessionId,
        conn: ConnId,
        tail: Option<Bounds>,
    ) {
        let Some(bounds) = tail else {
            return self.join(world, id, conn, &JoinFrom::Whole);
        };
        let Some(stream) = self.streams.get(id) else {
            return;
        };
        let Some(kept) = stream.book() else {
            let after = stream.last();
            return self.join(
                world,
                id,
                conn,
                &JoinFrom::After {
                    after,
                    replay_complete: true,
                    older: None,
                },
            );
        };
        let start = kept.history.start_before(kept.history.len(), bounds);
        let notes: Vec<Value> = kept
            .history
            .notes(start, kept.history.len())
            .filter_map(|json| serde_json::from_str(json).ok())
            .collect();
        let older = super::tail::older_of(stream.epoch(), &kept.history, start, Some(kept.number));
        let after = kept.at;
        let folder = self.live.get(id).map_or_default(|live| live.cwd.clone());
        for note in notes {
            let note = super::picker::note_for(world, conn, &folder, &note);
            world.notify(conn, super::feed::UPDATE, note);
        }
        self.join(
            world,
            id,
            conn,
            &JoinFrom::After {
                after,
                replay_complete: true,
                older: Some(older),
            },
        );
    }

    /// Answers the client that opened the session with its state.
    pub(super) fn answer_state(&self, world: &mut World, id: &SessionId, from: Caller) {
        let state = self.state_for(world, id, from.conn);
        world.answer(from.conn, from.req, Ok(state));
    }
}
