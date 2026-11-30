//! `session/options` (unstable ACP v2): the options a session would start with, without making or
//! opening one, and touching no session (no update, no list entry). For a new session it is what
//! `session/new` there would answer: the daemon's picker, the harness of `_meta`
//! `ai.localix/harness` (else the default) first, that harness's other options, and the slash
//! commands it last offered in that folder, else anywhere (`commands.rs`). A harness that
//! advertised `session.options` this run is asked for its folder, and what it answers is learned
//! for every picker; any other is answered from what the daemon learned of it (this run, or an
//! earlier one's facts, D5), as ACP lets a snapshot answer. With a `sessionId` it is what opening
//! that session would give: a live one's options and commands, else its harness's as last learned
//! in its folder, `-32002` for a session the daemon does not know. Each device is shown the picker
//! it may use (S1). Answered for a new session, a harness with no process is started after the
//! answer (`harnesses/warm.rs`), so the `session/new` that follows finds it ready; the gate let the
//! call through only for a device that may start a session there (`sessions.start`).

use localixd_contracts::acp::{Error, SessionOptionsRequest};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::meta::{HARNESS, HarnessPick};
use localixd_contracts::store::SessionRecord;
use serde_json::{Map, Value, json};

use super::{Sessions, Wait, Waiting, picker};
use crate::World;
use crate::effect::StoreCall;
use crate::machine::{self, Caller};

impl Sessions {
    /// The folder is real: the options of a new session in it, or of the session named.
    pub(super) fn options_of(
        &mut self,
        world: &mut World,
        from: Caller,
        request: &SessionOptionsRequest,
    ) {
        let folder: &std::path::Path = request.cwd.as_ref();
        let cwd = folder.to_string_lossy().into_owned();
        if let Some(id) = request.session_id.as_ref().map(super::ours) {
            if self.live.get(&id).is_some() {
                let mut state = self.state_for(world, &id, from.conn);
                if let Some(state) = state.as_object_mut() {
                    state.remove("_meta");
                }
                return world.answer(from.conn, from.req, Ok(state));
            }
            let waiting = machine::Waiting::Sessions(Waiting(Wait::OptionsOf {
                from,
                id: id.clone(),
            }));
            world.store(StoreCall::Get(id), waiting);
            return;
        }
        let picked = request
            .meta
            .as_ref()
            .and_then(|meta| meta.get(HARNESS).cloned())
            .and_then(|pick| serde_json::from_value::<HarnessPick>(pick).ok())
            .map(|pick| pick.id);
        let Some(harness) = picked.or_else(|| world.pool().default_harness().cloned()) else {
            let error = Error::invalid_params().data("no harness can run on this machine");
            return world.answer(from.conn, from.req, Err(error));
        };
        // A process learning started stays for the chat this client is about to start.
        self.learn_claimed(&harness);
        if !world.pool().advertised(&harness, &["session", "options"]) {
            let answer = self.offered(world, from.conn, (&harness, &cwd), true);
            world.answer(from.conn, from.req, Ok(answer));
            // The `session/new` this composer leads to finds the harness started (`warm.rs`).
            return world.warm(&harness);
        }
        let waiting = Wait::Optioned {
            from,
            harness: harness.clone(),
            cwd: cwd.clone(),
        };
        let waiting = machine::Waiting::Sessions(Waiting(waiting));
        if let Err(error) =
            world.ask_harness(&harness, "session/options", json!({ "cwd": cwd }), waiting)
        {
            world.answer(from.conn, from.req, Err(error));
        }
    }

    /// The harness said what a session in the folder would start with: learnt (its commands for
    /// the folder too), then answered as the daemon presents it.
    pub(super) fn optioned(
        &mut self,
        world: &mut World,
        from: Caller,
        (harness, cwd): (&HarnessId, &str),
        answer: &Value,
    ) {
        self.learn(world, harness, answer.get("configOptions"));
        self.learn_commands(world, (harness, cwd), answer.get("availableCommands"));
        let answer = self.offered(world, from.conn, (harness, cwd), true);
        world.answer(from.conn, from.req, Ok(answer));
    }

    /// A session not live: its harness's options as last learned, the picker offering others
    /// while it has had no turn there.
    pub(super) fn options_of_record(
        &mut self,
        world: &mut World,
        from: Caller,
        id: &SessionId,
        record: Option<SessionRecord>,
    ) {
        let Some(record) = record else {
            let error = Error::session_not_found(id.as_str().to_owned());
            return world.answer(from.conn, from.req, Err(error));
        };
        let place = (&record.harness, record.cwd.as_str());
        let answer = self.offered(world, from.conn, place, !record.kept);
        world.answer(from.conn, from.req, Ok(answer));
    }

    /// The answer: the picker and the harness's other options as `conn`'s device may use them in
    /// `cwd`, and the commands it last offered there (else anywhere), once it offered any.
    fn offered(
        &self,
        world: &World,
        conn: crate::ConnId,
        (harness, cwd): (&HarnessId, &str),
        switchable: bool,
    ) -> Value {
        let known = self.learned.get(harness).map_or(&[][..], Vec::as_slice);
        let options = picker::present(world.pool(), &self.learned, (harness, known), switchable);
        let mut options = Value::Array(options);
        picker::shown_to(world, conn, cwd, &mut options);
        let mut answer = Map::new();
        answer.insert("configOptions".to_owned(), options);
        if let Some(commands) = self.commands.of(harness, cwd) {
            answer.insert("availableCommands".to_owned(), commands.clone());
        }
        Value::Object(answer)
    }
}
