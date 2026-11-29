//! The one way a session's updates reach its watchers: merged (`merge.rs`), numbered and kept
//! (`stream.rs`), then sent to each watcher that may read the session. Everything here runs to its
//! end within one step, so a watcher joins between two updates, never inside one: it is sent the
//! stream up to now and added to the watchers at once (`join`), and every update after reaches it
//! as a watcher. Nothing is lost or sent twice.
//!
//! Not here yet: the lag limits (`LAG_LIMITS`, a watcher past 8 MiB unread held, then told
//! `behind`), which need the transport's unread bytes as an input.

use localixd_contracts::access::{Capability, Decision};
use localixd_contracts::ids::SessionId;
use localixd_contracts::meta::MetaKey;
use localixd_contracts::stream::GapReason;
use serde_json::{Map, Value, json};

use super::Sessions;
use super::epoch_of;
use super::merge::MERGE_MS;
use crate::machine;
use crate::{ConnId, World};

/// The ACP notification of a session update.
pub(super) const UPDATE: &str = "session/update";
/// `_ai.localix/session/gap`.
const GAP: &str = "_ai.localix/session/gap";

/// Where a joining client starts.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum JoinFrom {
    /// After update `after` of the stream; `replay_complete` when it asked for history, with
    /// `ai.localix/history` when it was given only the newest part.
    After {
        after: u64,
        replay_complete: bool,
        older: Option<Value>,
    },
    /// With the whole history the stream holds (`Stream::whole`), then `replay_complete`.
    Whole,
}

/// Whether a connection's device may read sessions; its folders are access's.
pub(super) fn reads(world: &World, conn: ConnId) -> bool {
    world
        .peers()
        .get(conn)
        .is_some_and(|peer| peer.grant().decisions.of(Capability::SessionsRead) != Decision::Deny)
}

/// Sends a client a kept update as it was kept, its picker as the client's device may use it
/// (`picker::note_for`) in the session's `folder`.
fn send_kept(world: &mut World, conn: ConnId, folder: &str, json: &str) {
    if let Ok(note) = serde_json::from_str::<Value>(json) {
        let note = super::picker::note_for(world, conn, folder, &note);
        world.notify(conn, UPDATE, note);
    }
}

impl Sessions {
    /// The session's stream, made with a fresh epoch when it has none.
    pub(super) fn ensure_stream(&mut self, world: &mut World, id: &SessionId) {
        self.streams
            .ensure(id, || epoch_of(world.random(), world.random()));
    }

    /// Makes `conn` a watcher of the session from where it starts: what the stream keeps since,
    /// then `replay_complete` with the cursor it is now at when it asked for history, then
    /// every update to come; every question still open is put to it. In one step.
    pub(super) fn join(
        &mut self,
        world: &mut World,
        id: &SessionId,
        conn: ConnId,
        from: &JoinFrom,
    ) {
        if world.peers().get(conn).is_none() {
            return;
        }
        self.ensure_stream(world, id);
        let folder = self.live.get(id).map_or_default(|live| live.cwd.clone());
        let Some(stream) = self.streams.get(id) else {
            return;
        };
        let notes: Vec<&str> = match from {
            JoinFrom::After { after, .. } => stream.after(*after).collect(),
            JoinFrom::Whole => stream.whole_history(),
        };
        for json in notes {
            send_kept(world, conn, &folder, json);
        }
        let complete = match from {
            JoinFrom::After {
                replay_complete, ..
            } => *replay_complete,
            JoinFrom::Whole => true,
        };
        if complete {
            let mut meta = Map::new();
            if let Some(cursor) = stream.cursor(stream.last()) {
                meta.insert(
                    MetaKey::Cursor.as_str().to_owned(),
                    cursor.to_string().into(),
                );
            }
            if let JoinFrom::After {
                older: Some(older), ..
            } = from
            {
                meta.insert(MetaKey::History.as_str().to_owned(), older.clone());
            }
            let done = json!({
                "sessionId": id.as_str(),
                "update": { "sessionUpdate": "replay_complete" },
                "_meta": meta,
            });
            world.notify(conn, UPDATE, done);
        }
        let last = stream.last();
        self.watching
            .entry(conn)
            .or_default()
            .insert(id.clone(), last);
        let Some(live) = self.live.get_mut(id) else {
            return;
        };
        if live.peers.insert(conn) {
            self.offer_asks(world, id, conn);
        }
    }

    /// The client stops watching: its questions are withdrawn.
    pub(super) fn leave(&mut self, world: &mut World, id: &SessionId, conn: ConnId) {
        if let Some(sessions) = self.watching.get_mut(&conn) {
            sessions.remove(id);
        }
        if let Some(live) = self.live.get_mut(id) {
            live.peers.remove(&conn);
        }
        self.withdraw_asks(world, id, conn);
    }

    /// Tells a client it did not get every update of a session, and why.
    pub(super) fn tell_gap(world: &mut World, conn: ConnId, id: &SessionId, reason: GapReason) {
        let params = json!({ "sessionId": id.as_str(), "reason": reason });
        world.notify(conn, GAP, params);
    }

    /// An update of the daemon's own (`update` only) for every watcher but `except`.
    pub(super) fn broadcast(
        &mut self,
        world: &mut World,
        id: &SessionId,
        update: Value,
        except: Option<ConnId>,
    ) {
        let mut note = Map::new();
        note.insert("sessionId".to_owned(), id.as_str().into());
        note.insert("update".to_owned(), update);
        let note = Value::Object(note);
        self.emit(world, id, note, except);
    }

    /// An update of a session for its watchers. Text chunks may wait a few milliseconds to go
    /// as one; one that skips a client (whose own change it reports) goes at once, after what
    /// waits.
    pub(super) fn emit(
        &mut self,
        world: &mut World,
        id: &SessionId,
        note: Value,
        except: Option<ConnId>,
    ) {
        let at = world.wall_millis();
        if except.is_some() {
            self.flush(world, id);
            self.publish(world, id, note, at, except);
            return;
        }
        let now = world.now();
        let offered = self
            .mergers
            .entry(id.clone())
            .or_default()
            .offer(note, at, now, MERGE_MS);
        for (note, at) in offered.out {
            self.publish(world, id, note, at, None);
        }
        self.rearm(world);
    }

    /// Sends what waits in the session's merger now: before a question, or a turn's end.
    pub(super) fn flush(&mut self, world: &mut World, id: &SessionId) {
        let waiting = self.mergers.get_mut(id).map(super::merge::Merger::flush);
        for (note, at) in waiting.into_iter().flatten() {
            self.publish(world, id, note, at, None);
        }
        self.rearm(world);
    }

    /// The merge moment came: every chunk due by now goes.
    pub(super) fn merge_due(&mut self, world: &mut World) {
        let now = world.now();
        let due: Vec<SessionId> = self
            .mergers
            .iter()
            .filter(|(_, merger)| merger.due().is_some_and(|at| at <= now))
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            self.flush(world, &id);
        }
        self.rearm(world);
    }

    /// The one merge moment armed: the earliest chunk's, or none.
    fn rearm(&mut self, world: &mut World) {
        self.mergers.retain(|_, merger| merger.due().is_some());
        let next = self
            .mergers
            .values()
            .filter_map(super::merge::Merger::due)
            .min();
        let due = machine::Due::Sessions(super::Due::Merge);
        match next {
            Some(at) => world.arm(at, due),
            None => {
                world.disarm(&due);
            }
        }
    }

    fn publish(
        &mut self,
        world: &mut World,
        id: &SessionId,
        note: Value,
        at: u64,
        except: Option<ConnId>,
    ) {
        self.ensure_stream(world, id);
        let Some(numbered) = self.streams.push(id, note, at) else {
            return;
        };
        let Some(live) = self.live.get(id) else {
            return;
        };
        let folder = live.cwd.clone();
        let peers: Vec<ConnId> = live
            .peers
            .iter()
            .copied()
            .filter(|conn| Some(*conn) != except)
            .collect();
        for conn in peers {
            if !reads(world, conn) {
                continue;
            }
            let Some(seq) = self
                .watching
                .get_mut(&conn)
                .and_then(|sessions| sessions.get_mut(id))
            else {
                continue;
            };
            *seq = numbered.seq;
            let note = super::picker::note_for(world, conn, &folder, &numbered.note);
            world.notify(conn, UPDATE, note);
        }
    }
}
