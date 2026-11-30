//! `session/new`: the harness `_meta` `ai.localix/harness` names (else the default) is asked
//! `session/new` with the client's folder and MCP servers (D4: not its `_meta`), the harness's
//! session gets the daemon's id from the store (D5), its stream is born whole and the client
//! watches it. The answer is the session's state (the daemon's picker first) and is held until the
//! list has the session (`index::Event::Listed`), so a client hears `sessions/changed` before it.

use localixd_contracts::acp::{Error, NewSessionRequest};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::meta::{HARNESS, HarnessPick};
use localixd_contracts::store::HarnessFacts;
use serde_json::{Map, Value, json};

use super::epoch_of;
use super::feed::JoinFrom;
use super::live::Live;
use super::{Event, Sessions, Wait, Waiting, picker, rules};
use crate::effect::StoreCall;
use crate::machine::{self, Caller};
use crate::{ConnId, World};

impl Sessions {
    /// What a client gets back about a session's state: its options as the picker presents
    /// them (a mode's unguarded values marked, `rules.rs`), the commands its harness offered, and its harness.
    pub(super) fn state_of(&self, world: &World, id: &SessionId) -> Value {
        let Some(live) = self.live.get(id) else {
            return json!({});
        };
        let mut options = picker::present(
            world.pool(),
            &self.learned,
            (&live.harness, &live.options),
            live.switchable,
        );
        if let Some(rules) = self.rules.get(&live.harness) {
            rules::mark_unguarded(&mut options, &rules.unguarded);
        }
        let mut state = Map::new();
        state.insert("configOptions".to_owned(), Value::Array(options));
        if let Some(commands) = &live.commands {
            state.insert("availableCommands".to_owned(), commands.clone());
        }
        state.insert(
            "_meta".to_owned(),
            picker::harness_meta(world.pool(), &live.harness),
        );
        Value::Object(state)
    }

    /// The session's state as `conn`'s device is shown it: its picker narrowed to the harnesses
    /// that device may start a session on (`picker::shown_to`).
    pub(super) fn state_for(&self, world: &World, id: &SessionId, conn: ConnId) -> Value {
        let mut state = self.state_of(world, id);
        if let Some(live) = self.live.get(id) {
            picker::shown_to(world, conn, &live.cwd, &mut state["configOptions"]);
        }
        state
    }

    /// The options `tell_options` returned, as the client `conn` that asked is shown them.
    pub(super) fn options_for(
        &self,
        world: &World,
        id: &SessionId,
        conn: ConnId,
        mut options: Value,
    ) -> Value {
        if let Some(live) = self.live.get(id) {
            picker::shown_to(world, conn, &live.cwd, &mut options);
        }
        options
    }

    /// Learns a harness's options, for pickers of sessions elsewhere, and tells the store.
    pub(super) fn learn(
        &mut self,
        world: &mut World,
        harness: &HarnessId,
        options: Option<&Value>,
    ) {
        let Some(options) = options.and_then(Value::as_array) else {
            return;
        };
        self.learned.insert(harness.clone(), options.clone());
        let options_at = self.learned_at(world, harness);
        let Ok(options) = serde_json::from_value(Value::Array(options.clone())) else {
            return;
        };
        let change = HarnessFacts {
            options: Some(options),
            options_at,
            ..HarnessFacts::default()
        };
        let call = StoreCall::SaveFacts {
            harness: harness.clone(),
            change: Box::new(change),
        };
        world.store(call, machine::Waiting::Sessions(Waiting(Wait::Written)));
    }

    pub(super) fn new_session(world: &mut World, from: Caller, mut request: NewSessionRequest) {
        let picked = request
            .meta
            .take()
            .and_then(|meta| meta.get(HARNESS).cloned())
            .and_then(|pick| serde_json::from_value::<HarnessPick>(pick).ok())
            .map(|pick| pick.id);
        let Some(harness) = picked.or_else(|| world.pool().default_harness().cloned()) else {
            let error = Error::invalid_params().data("no harness can run on this machine");
            return world.answer(from.conn, from.req, Err(error));
        };
        let cwd = request
            .cwd
            .clone()
            .into_inner()
            .to_string_lossy()
            .into_owned();
        let mcp = world
            .serialized(&request.mcp_servers)
            .unwrap_or_else(|_| json!([]));
        let made = json!({ "cwd": cwd, "mcpServers": mcp });
        let initial = request
            .config_options
            .iter()
            .filter_map(|entry| serde_json::to_value(entry).ok())
            .collect();
        let waiting = Wait::Made {
            from,
            harness: harness.clone(),
            cwd,
            mcp,
            initial,
        };
        let waiting = machine::Waiting::Sessions(Waiting(waiting));
        if let Err(error) = world.ask_harness(&harness, "session/new", made, waiting) {
            world.answer(from.conn, from.req, Err(error));
        }
    }

    /// The harness made the session: the store is asked its id.
    pub(super) fn made(
        world: &mut World,
        (from, harness, cwd, mcp): (Caller, HarnessId, String, Value),
        answer: Value,
    ) {
        let Some(harness_session) = answer["sessionId"].as_str().map(str::to_owned) else {
            let error = Error::internal_error().data("the harness gave no session id");
            return world.answer(from.conn, from.req, Err(error));
        };
        let call = StoreCall::IdFor {
            harness: harness.clone(),
            harness_session: harness_session.clone(),
            cwd: cwd.clone(),
        };
        let waiting = Wait::Stored {
            from,
            harness,
            harness_session,
            cwd,
            answer,
            mcp,
        };
        world.store(call, machine::Waiting::Sessions(Waiting(waiting)));
    }

    /// The session has the daemon's id: it is live, its stream born whole, the client watches
    /// it, the list is told, and the answer waits for the list.
    pub(super) fn stored(&mut self, world: &mut World, waiting: Wait, id: SessionId) {
        let Wait::Stored {
            from,
            harness,
            harness_session,
            cwd,
            answer,
            mcp,
        } = waiting
        else {
            return;
        };
        let mut live = Live::new(harness.clone(), harness_session.clone(), cwd.clone());
        live.switchable = true;
        live.open = true;
        live.made_mcp = Some(mcp);
        live.options = answer["configOptions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        live.commands = answer.get("availableCommands").cloned();
        live.spoke_at = Some(world.now());
        self.learn(world, &harness, answer.get("configOptions"));
        self.learn_commands(world, (&harness, &cwd), answer.get("availableCommands"));
        self.live.add(id.clone(), live);
        self.held.used(&id, &harness);
        self.streams
            .born(&id, epoch_of(world.random(), world.random()));
        let from_start = JoinFrom::After {
            after: 0,
            replay_complete: false,
            older: None,
        };
        self.join(world, &id, from.conn, &from_start);
        let mut state = Map::new();
        state.insert("sessionId".to_owned(), id.as_str().into());
        if let Value::Object(rest) = self.state_for(world, &id, from.conn) {
            state.extend(rest);
        }
        self.announcing
            .insert(id.clone(), (from, Value::Object(state)));
        world.emit(machine::Event::Sessions(Event::Created {
            session: id,
            harness,
            harness_session,
            cwd,
        }));
    }
}
