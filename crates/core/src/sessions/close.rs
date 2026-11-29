//! The last watcher leaving: its turn cancelled when its device may cancel (D6), else it goes on;
//! an idle session held open in its harness when its files are followed, within the count, else
//! closed there.

use localixd_contracts::access::{Capability, Decision};
use localixd_contracts::ids::SessionId;
use serde_json::json;

use super::{Sessions, Wait, Waiting};
use crate::World;
use crate::machine::{self, Caller};

impl Sessions {
    /// The client stops watching. The last one to: its turn is cancelled when its device may
    /// cancel (D6), else it goes on; an idle one is held open, or closed in its harness.
    pub(super) fn close(&mut self, world: &mut World, from: Caller, id: &SessionId) {
        self.closed.entry(from.conn).or_default().insert(id.clone());
        if self.live.get(id).is_none() {
            return world.answer(from.conn, from.req, Ok(json!({})));
        }
        self.leave(world, id, from.conn);
        let Some(live) = self.live.get(id) else {
            return;
        };
        if !live.peers.is_empty() || live.busy() {
            if live.peers.is_empty() && live.running && may(world, from, Capability::SessionsCancel)
            {
                self.cancel(world, id);
            }
            return world.answer(from.conn, from.req, Ok(json!({})));
        }
        self.left(world, id, Some(from));
    }

    /// The last watcher left an idle session: held when its harness's files are followed, else
    /// closed there.
    fn left(&mut self, world: &mut World, id: &SessionId, from: Option<Caller>) {
        let Some(harness) = self.live.get(id).map(|live| live.harness.clone()) else {
            return;
        };
        if self.follows.contains(&harness) {
            self.held.used(id, &harness);
            self.trim(world, &harness);
            if let Some(from) = from {
                world.answer(from.conn, from.req, Ok(json!({})));
            }
            return;
        }
        self.close_there(world, id, from);
    }

    /// A turn ended or a session was left: past the bound, the least recently used are closed.
    pub(super) fn settled(&mut self, world: &mut World, id: &SessionId) {
        let Some(live) = self.live.get(id) else {
            return;
        };
        if live.peers.is_empty() && self.follows.contains(&live.harness) {
            let harness = live.harness.clone();
            self.trim(world, &harness);
        }
    }

    fn trim(&mut self, world: &mut World, harness: &localixd_contracts::ids::HarnessId) {
        let live = &self.live;
        let closing = self.held.trim(harness, |id| {
            live.get(id).is_some_and(super::live::Live::unneeded)
        });
        for id in closing {
            self.close_there(world, &id, None);
        }
    }

    /// Closes a session in its harness and stops serving it; its stream stays.
    pub(super) fn close_there(&mut self, world: &mut World, id: &SessionId, from: Option<Caller>) {
        self.held.forget(id);
        self.mergers.remove(id);
        let Some(live) = self.live.remove(id) else {
            return;
        };
        let params = json!({ "sessionId": live.harness_session });
        let waiting = machine::Waiting::Sessions(Waiting(Wait::Closed { from }));
        if live.open
            && world
                .ask_harness(&live.harness, "session/close", params, waiting)
                .is_ok()
        {
            return;
        }
        if let Some(from) = from {
            world.answer(from.conn, from.req, Ok(json!({})));
        }
    }
}

/// Whether the client's device may do `capability` (its folders and harnesses are access's).
fn may(world: &World, from: Caller, capability: Capability) -> bool {
    world
        .peers()
        .get(from.conn)
        .is_some_and(|peer| peer.grant().decisions.of(capability) == Decision::Allow)
}
