//! `session/delete`: a running turn cancelled and ended first, then deleted in its harness, and
//! nothing of it kept; the other machines hear.

use localixd_contracts::ids::SessionId;
use serde_json::json;

use super::{Event, Sessions, Wait, Waiting};
use crate::World;
use crate::effect::StoreCall;
use crate::machine::{self, Caller};

impl Sessions {
    pub(super) fn delete(world: &mut World, from: Caller, id: &SessionId) {
        let waiting = Wait::Deleting {
            from,
            id: id.clone(),
        };
        world.store(
            StoreCall::Get(id.clone()),
            machine::Waiting::Sessions(Waiting(waiting)),
        );
    }

    /// The record of a session to delete: its turn cancelled, then deleted in its harness.
    pub(super) fn deleting(
        &mut self,
        world: &mut World,
        from: Caller,
        id: &SessionId,
        record: Option<localixd_contracts::store::SessionRecord>,
    ) {
        let Some(record) = record else {
            return world.answer(from.conn, from.req, Ok(json!({})));
        };
        if self.live.get(id).is_some_and(|live| live.running) {
            self.cancel(world, id);
            self.fail_turn(world, id, "the session was deleted");
        }
        let params = json!({ "sessionId": record.harness_session });
        let waiting = Wait::Deleted {
            from,
            id: id.clone(),
            harness: record.harness.clone(),
            harness_session: record.harness_session,
            cwd: record.cwd,
        };
        if let Err(error) = world.ask_harness(
            &record.harness,
            "session/delete",
            params,
            machine::Waiting::Sessions(Waiting(waiting)),
        ) {
            world.answer(from.conn, from.req, Err(error));
        }
    }

    /// Deleted in its harness: nothing of it is kept, and the other machines hear.
    pub(super) fn deleted(&mut self, world: &mut World, waiting: Wait) {
        let Wait::Deleted {
            from,
            id,
            harness,
            harness_session,
            cwd,
        } = waiting
        else {
            return;
        };
        self.live.remove(&id);
        self.held.forget(&id);
        self.mergers.remove(&id);
        self.streams.drop(&id);
        self.prompts.forget(&id);
        for sessions in self.watching.values_mut() {
            sessions.remove(&id);
        }
        let waiting = machine::Waiting::Sessions(Waiting(Wait::Written));
        world.store(StoreCall::Remove(id.clone()), waiting);
        world.emit(machine::Event::Sessions(Event::Deleted {
            session: id,
            harness,
            harness_session,
            cwd,
        }));
        world.answer(from.conn, from.req, Ok(json!({})));
    }
}
