//! A session moved to another harness by its picker. While a session made by `session/new` has had
//! no turn (`switchable`: its harness keeps nothing of it), a model of another harness is a value
//! its picker offers, however often it is opened and by however many daemons, and choosing it
//! opens a session there with the same folder and MCP servers and sets the model there; only then
//! is the one in the old harness ended, the daemon's id kept (the store's id map points at the new
//! one, D5) and the new harness's options answered. From its first turn (a prompt taken, or a turn
//! the harness says it runs; or for a session the harness keeps, `SessionRecord::kept`) it stays in its harness and its picker offers that one
//! alone, told by `config_option_update` (`narrow`): a value the picker does not offer is refused,
//! as ACP's session config options say.
//!
//! A harness that cannot start or refuses the model answers the asker with its reason: its new
//! session is ended, the session stays where it was with its options, and no watcher hears a thing
//! (a refused set leaves everything unchanged, ACP v2 session config options). What asks of the session meanwhile waits in its queue; nothing waits on a period (E5).

use localixd_contracts::acp::Error;
use localixd_contracts::ids::{HarnessId, SessionId};
use serde_json::{Value, json};

use super::{Event, Sessions, Wait, Waiting, picker};
use crate::World;
use crate::effect::StoreCall;
use crate::machine::{self, Caller};

/// Why a picker's value is refused when the session's picker does not offer it.
const ELSEWHERE: &str = "not a model this session can take; start a new one for another harness";
const NOT_OFFERED: &str = "not a model this session offers";

/// What a value of the daemon's picker asks of a session.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Pick {
    /// A model of its harness: the harness's own model option (`configId`) set to it.
    Model(Value, String),
    /// Its harness alone, which offers no models: nothing to set.
    Same,
    /// A model (or none) of another harness: the session moves there.
    Move(HarnessId, Option<String>),
    /// Not a value the session's picker offers.
    Refused(&'static str),
}

impl Sessions {
    /// What `value` asks of the session, read against what its picker offers now.
    pub(super) fn pick(&self, world: &World, id: &SessionId, value: &str) -> Pick {
        let Some(live) = self.live.get(id) else {
            return Pick::Refused(NOT_OFFERED);
        };
        let presented = picker::present(
            world.pool(),
            &self.learned,
            (&live.harness, &live.options),
            live.switchable,
        );
        let (harness, model) = picker::split(value);
        let own = harness == live.harness.as_str();
        if !presented
            .first()
            .is_some_and(|it| picker::offers(it, value))
        {
            return Pick::Refused(if own { NOT_OFFERED } else { ELSEWHERE });
        }
        if !own {
            return HarnessId::try_from(harness.to_owned())
                .map_or(Pick::Refused(NOT_OFFERED), |harness| {
                    Pick::Move(harness, model.map(str::to_owned))
                });
        }
        let config = picker::model_option(&live.options).map(|option| option["configId"].clone());
        match (config, model) {
            (Some(config), Some(model)) => Pick::Model(config, model.to_owned()),
            (None, None) => Pick::Same,
            _ => Pick::Refused(NOT_OFFERED),
        }
    }

    /// The session stays in its harness from now on: its picker offers that one alone, and every
    /// watcher hears it (one that opens it later has it in its answer).
    pub(super) fn narrow(&mut self, world: &mut World, id: &SessionId) {
        let Some(live) = self.live.get_mut(id).filter(|live| live.switchable) else {
            return;
        };
        live.switchable = false;
        if !live.peers.is_empty() {
            self.tell_options(world, id, None);
        }
    }

    /// Asks `harness` for a session in the same folder with the same MCP servers.
    pub(super) fn move_to(
        &mut self,
        world: &mut World,
        from: Caller,
        id: &SessionId,
        harness: &HarnessId,
        model: Option<String>,
    ) {
        let Some(live) = self.live.get_mut(id) else {
            return;
        };
        let mcp = live
            .made_mcp
            .clone()
            .or_else(|| live.mcp_servers.clone())
            .unwrap_or_else(|| json!([]));
        let params = json!({ "cwd": live.cwd, "mcpServers": mcp });
        live.moving = true;
        let waiting = Wait::Moved {
            from,
            id: id.clone(),
            harness: harness.clone(),
            model,
        };
        let waiting = machine::Waiting::Sessions(Waiting(waiting));
        if let Err(error) = world.ask_harness(harness, "session/new", params, waiting) {
            self.stay(world, from, id, Err(error));
        }
    }

    /// The new harness answered `session/new`: the chosen model is set there first, unless it is
    /// already its current one or the harness offers no model choice; then the session moves.
    pub(super) fn moved(&mut self, world: &mut World, wait: Wait, result: Result<Value, Error>) {
        let Wait::Moved {
            from,
            id,
            harness,
            model,
        } = wait
        else {
            return;
        };
        let made = result.and_then(|answer| match answer["sessionId"].as_str() {
            Some(theirs) => Ok((theirs.to_owned(), answer)),
            None => Err(Error::internal_error().data("the harness gave no session id")),
        });
        let (theirs, made) = match made {
            Ok(made) => made,
            Err(error) => return self.stay(world, from, &id, Err(error)),
        };
        let options = made["configOptions"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        let set = picker::model_option(options)
            .zip(model.as_deref())
            .filter(|(option, model)| option["currentValue"] != *model)
            .map(|(option, model)| (option["configId"].clone(), model.to_owned()));
        let Some((config, model)) = set else {
            return self.commit(world, (from, &id), (&harness, &theirs), &made);
        };
        let params =
            json!({ "sessionId": theirs, "configId": config, "type": "id", "value": model });
        let waiting = Wait::MoveSet {
            from,
            id: id.clone(),
            harness: harness.clone(),
            theirs: theirs.clone(),
            made,
        };
        let waiting = machine::Waiting::Sessions(Waiting(waiting));
        if let Err(error) =
            world.ask_harness(&harness, "session/set_config_option", params, waiting)
        {
            close_in(world, &harness, &theirs);
            self.stay(world, from, &id, Err(error));
        }
    }

    /// The new harness set the chosen model: the session moves with the options that result.
    /// One it refused ends the new session and leaves the old one as it was.
    pub(super) fn move_set(&mut self, world: &mut World, wait: Wait, result: Result<Value, Error>) {
        let Wait::MoveSet {
            from,
            id,
            harness,
            theirs,
            mut made,
        } = wait
        else {
            return;
        };
        match result {
            Ok(set) => {
                if let Some(options) = set.get("configOptions") {
                    made["configOptions"] = options.clone();
                }
                self.commit(world, (from, &id), (&harness, &theirs), &made);
            }
            Err(error) => {
                close_in(world, &harness, &theirs);
                self.stay(world, from, &id, Err(error));
            }
        }
    }

    /// The move did not happen: the session is as it was, nobody but the asker hears of it, and
    /// what waited for it goes on.
    fn stay(
        &mut self,
        world: &mut World,
        from: Caller,
        id: &SessionId,
        answer: Result<Value, Error>,
    ) {
        if let Some(live) = self.live.get_mut(id) {
            live.moving = false;
        }
        world.answer(from.conn, from.req, answer);
        self.pump(world, id);
    }

    /// The session moves to the new harness's session under the same id: the one it left is
    /// ended, the store's id map and the list are told, every watcher hears the new options and
    /// the asker gets them.
    fn commit(
        &mut self,
        world: &mut World,
        (from, id): (Caller, &SessionId),
        (harness, theirs): (&HarnessId, &str),
        made: &Value,
    ) {
        let Some(mut live) = self.live.remove(id) else {
            // Closed or deleted while it moved: the new harness's session is not kept either.
            close_in(world, harness, theirs);
            let error = Error::session_not_found(id.as_str().to_owned());
            return world.answer(from.conn, from.req, Err(error));
        };
        if live.open {
            close_in(world, &live.harness, &live.harness_session);
        }
        live.harness = harness.clone();
        theirs.clone_into(&mut live.harness_session);
        live.open = true;
        live.moving = false;
        live.options = made["configOptions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        live.commands = made.get("availableCommands").cloned();
        live.spoke_at = Some(world.now());
        let cwd = live.cwd.clone();
        self.live.add(id.clone(), live);
        self.held.forget(id);
        self.held.used(id, harness);
        self.seen.remove(id);
        self.learn(world, harness, made.get("configOptions"));
        self.learn_commands(world, (harness, &cwd), made.get("availableCommands"));
        let rebind = StoreCall::Rebind {
            id: id.clone(),
            harness: harness.clone(),
            harness_session: theirs.to_owned(),
        };
        world.store(rebind, machine::Waiting::Sessions(Waiting(Wait::Written)));
        world.emit(machine::Event::Sessions(Event::Created {
            session: id.clone(),
            harness: harness.clone(),
            harness_session: theirs.to_owned(),
            cwd,
        }));
        let options = self.tell_options(world, id, Some(from.conn));
        let options = self.options_for(world, id, from.conn, options);
        world.answer(from.conn, from.req, Ok(json!({ "configOptions": options })));
        self.pump(world, id);
    }
}

/// Ends a harness's session the daemon no longer serves; nobody waits for the answer.
pub(super) fn close_in(world: &mut World, harness: &HarnessId, theirs: &str) {
    let params = json!({ "sessionId": theirs });
    let waiting = machine::Waiting::Sessions(Waiting(Wait::Closed { from: None }));
    // A harness that cannot be asked has nothing open to end.
    let _ended = world.ask_harness(harness, "session/close", params, waiting);
}
