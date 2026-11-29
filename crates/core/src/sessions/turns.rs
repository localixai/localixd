//! A session's turns and what a client asks of an open session: a prompt is answered once its
//! harness has taken it (v2: the `messageId`), the turn reported by the harness's `state_update`s
//! to every watcher; one sent again with its key is answered as the first (`prompt_keys.rs`). A
//! turn goes on when the client that started it leaves; only `session/cancel` stops it (D6).

use localixd_contracts::acp::{Error, PromptRequest};
use localixd_contracts::ids::SessionId;
use serde_json::{Value, json};

use super::feed::JoinFrom;
use super::live::Work;
use super::prompt_keys::{Once, stamp};
use super::{Sessions, Wait, Waiting};
use crate::World;
use crate::effect::StoreCall;
use crate::machine::{self, Caller};

impl Sessions {
    pub(super) fn prompt(
        &mut self,
        world: &mut World,
        from: Caller,
        request: &PromptRequest,
        raw: Value,
    ) {
        let id = super::ours(&request.session_id);
        if self
            .closed
            .get(&from.conn)
            .is_some_and(|closed| closed.contains(&id))
        {
            let error = Error::session_not_found(id.as_str().to_owned());
            return world.answer(from.conn, from.req, Err(error));
        }
        let key = request
            .idempotency_key
            .as_ref()
            .map(|key| key.as_str().to_owned());
        if let Some(key) = &key {
            match self.prompts.once(&id, key, from) {
                Once::Put => {}
                Once::Wait => return,
                Once::Answered(answer) => return world.answer(from.conn, from.req, Ok(answer)),
            }
        }
        let work = Work::Prompt { from, raw, key };
        let ready = self.live.get(&id).is_some_and(|live| {
            live.open
                && !live.opening
                && !live.moving
                && live.queue.is_empty()
                && live.peers.contains(&from.conn)
        });
        if ready {
            self.put(world, &id, work);
        } else {
            self.attach(world, id, work);
        }
    }

    /// A prompt whose session is open: its client joins from now on if it does not watch yet,
    /// then the prompt is put.
    pub(super) fn put_ready(&mut self, world: &mut World, id: &SessionId, work: Work) {
        let from = work.from();
        let watching = self
            .watching
            .get(&from.conn)
            .is_some_and(|sessions| sessions.contains_key(id));
        if !watching {
            let (running, turn_from) = self
                .live
                .get(id)
                .map_or((false, None), |live| (live.running, live.turn_from));
            let last = self.streams.get(id).map_or(0, super::stream::Stream::last);
            let after = if running {
                turn_from.unwrap_or(last + 1).saturating_sub(1)
            } else {
                last
            };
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
        }
        self.put(world, id, work);
    }

    /// Puts a prompt to the session's harness: the turn begins at once, so an opening that
    /// starts now joins it instead of replaying under it.
    fn put(&mut self, world: &mut World, id: &SessionId, work: Work) {
        let Work::Prompt { from, mut raw, key } = work else {
            return;
        };
        let Some(live) = self.live.get_mut(id) else {
            return world.answer(
                from.conn,
                from.req,
                Err(Error::session_not_found(id.as_str().to_owned())),
            );
        };
        let fresh = !live.running;
        live.trailing = None;
        let (harness, harness_session) = (live.harness.clone(), live.harness_session.clone());
        // Its first turn: the session stays in its harness from now on.
        self.narrow(world, id);
        self.begin_turn(world, id);
        let keyed = key.is_some();
        let key = key.unwrap_or_else(|| uuid(world));
        self.prompts.taking(id, &key);
        let prompt = raw["prompt"].clone();
        raw["sessionId"] = harness_session.into();
        let waiting = Wait::Prompted {
            from,
            id: id.clone(),
            key,
            keyed,
            fresh,
            prompt,
        };
        if let Err(error) = world.ask_harness(
            &harness,
            "session/prompt",
            raw,
            machine::Waiting::Sessions(Waiting(waiting.clone())),
        ) {
            self.prompted(world, waiting, Err(error));
        }
    }

    /// The harness took the prompt, or refused it.
    pub(super) fn prompted(
        &mut self,
        world: &mut World,
        waiting: Wait,
        result: Result<Value, Error>,
    ) {
        let Wait::Prompted {
            from,
            id,
            key,
            keyed,
            fresh,
            prompt,
        } = waiting
        else {
            return;
        };
        if let Ok(answer) = &result {
            self.keep(world, &id);
            let message = answer["messageId"].as_str().unwrap_or_default().to_owned();
            if !self.prompts.took(&id, &key, &message) {
                let mut update = json!({ "sessionUpdate": "user_message", "messageId": message, "content": prompt });
                stamp(&mut update, &key);
                self.broadcast(world, &id, update, None);
            }
        } else {
            self.prompts.dropped(&id, &key);
            if fresh {
                self.end_turn(world, &id);
            }
        }
        if keyed {
            for waiter in self.prompts.answered(&id, &key, &result) {
                world.answer(waiter.conn, waiter.req, result.clone());
            }
        }
        world.answer(from.conn, from.req, result);
    }

    /// The harness took the session's first prompt, or runs a turn of it: it keeps the session
    /// from now on, and so does the store's id map (D5).
    pub(super) fn keep(&mut self, world: &mut World, id: &SessionId) {
        let Some(live) = self.live.get_mut(id).filter(|live| !live.kept) else {
            return;
        };
        live.kept = true;
        let waiting = machine::Waiting::Sessions(Waiting(Wait::Written));
        world.store(StoreCall::Keep(id.clone()), waiting);
    }

    /// A turn began: a client that joins from now on gets it from here.
    pub(super) fn begin_turn(&mut self, world: &mut World, id: &SessionId) {
        if self.live.get(id).is_none_or(|live| live.running) {
            return;
        }
        self.flush(world, id);
        let next = self.streams.get(id).map_or(1, |stream| stream.last() + 1);
        if let Some(live) = self.live.get_mut(id) {
            live.running = true;
            live.turn_from = Some(next);
        }
        self.turned(world, id);
    }

    /// The turn ended: its updates go into the book, ready for the next opening; a session
    /// nobody watches now counts among those held.
    pub(super) fn end_turn(&mut self, world: &mut World, id: &SessionId) {
        let Some(live) = self.live.get_mut(id).filter(|live| live.running) else {
            return;
        };
        live.running = false;
        live.turn_from = None;
        self.flush(world, id);
        self.streams.counted(id, super::stream::Stream::fold);
        self.turned(world, id);
        self.settled(world, id);
    }

    /// The turn cannot go on: watchers get v2's idle error `state_update`.
    pub(super) fn fail_turn(&mut self, world: &mut World, id: &SessionId, message: &str) {
        if !self.live.get(id).is_some_and(|live| live.running) {
            return;
        }
        let update = json!({ "sessionUpdate": "state_update", "state": "idle", "stopReason": "error", "error": { "code": -32603, "message": message } });
        self.broadcast(world, id, update, None);
        self.end_turn(world, id);
    }

    /// Stops the turn; every question it left open is answered as cancelled.
    pub(super) fn cancel(&mut self, world: &mut World, id: &SessionId) {
        let Some(live) = self.live.get(id) else {
            return;
        };
        let (open, harness, harness_session) = (
            live.open,
            live.harness.clone(),
            live.harness_session.clone(),
        );
        self.cancel_asks(world, id);
        if open {
            world.notify_harness(
                &harness,
                "session/cancel",
                json!({ "sessionId": harness_session }),
            );
        }
    }
}

/// A fresh UUID v4 from the run's random numbers: the daemon's own key for a prompt sent
/// without one.
fn uuid(world: &mut World) -> String {
    let (high, low) = (world.random(), world.random());
    let bytes: u128 =
        (u128::from(high) << 64 | u128::from(low)) & !(0xF000 << 64) & !(0xC000_0000_0000_0000);
    let bytes = bytes | (0x4000 << 64) | 0x8000_0000_0000_0000;
    let hex = format!("{bytes:032x}");
    let part = |from: usize, to: usize| hex.get(from..to).unwrap_or_default().to_owned();
    format!(
        "{}-{}-{}-{}-{}",
        part(0, 8),
        part(8, 12),
        part(12, 16),
        part(16, 20),
        part(20, 32)
    )
}
