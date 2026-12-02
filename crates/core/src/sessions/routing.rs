//! What a harness's `session/update`s become on their way to the clients: our session ids for its
//! own, its option changes folded into the daemon's picker, the turn followed from its
//! `state_update`s (so a joining client gets the running turn from its start), a replay's history
//! to the client that asked alone, the person's message keyed (`ai.localix/prompt`) and a
//! subagent's work marked by the harness's rules (`ai.localix/subagent`, `subagents.rs`). A
//! subagent's own session, once the parent's `subagent_update` names it, goes to the parent's
//! watchers under its own id, unlearnt from; an update of any other session the daemon does not
//! serve is dropped.

use localixd_contracts::ids::SessionId;
use localixd_contracts::wire::Meta;
use serde_json::{Value, json};

use super::call::{HarnessNote, Update};
use super::kinds::Kind;
use super::live::Replay;
use super::{Event, Sessions, subagents};
use crate::machine;
use crate::{HarnessConn, World};

impl Sessions {
    /// A harness's `session/update`, with the `_meta` its update came with before the boundary's
    /// cut (`access::boundary::said`), read only by the harness's `subagents` rules (D4).
    pub(crate) fn harness_update(
        &mut self,
        world: &mut World,
        conn: HarnessConn,
        note: HarnessNote,
        said: Option<&Meta>,
    ) {
        match note {
            HarnessNote::Update(update) => self.update(world, conn, *update, said),
            HarnessNote::Complete(params) => self.completed(world, conn, &params),
        }
    }

    pub(super) fn update(
        &mut self,
        world: &mut World,
        conn: HarnessConn,
        mut update: Update,
        said: Option<&Meta>,
    ) {
        let Some(harness) = world.pool().harness_of(conn).cloned() else {
            return;
        };
        let Some(id) = self.live.of(&harness, &update.session_id) else {
            if let Some(parent) = self.live.parent_of(&harness, &update.session_id) {
                // A subagent its subagent starts is followed for the same watchers.
                if let Some(child) = subagent_session(&update.update) {
                    self.live.follow_subagent(&harness, child, &parent);
                }
                self.subagent_update(world, &parent, update);
            }
            return;
        };
        let kind = Kind::of(&update.update);
        if kind == Kind::SessionMessage {
            rename(&mut update.update, &update.session_id, &id);
        }
        if let Some(child) = subagent_session(&update.update) {
            self.live.follow_subagent(&harness, child, &id);
        }
        let ended = kind == Kind::State && update.update["state"] == "idle";
        if let Some(live) = self.live.get_mut(&id) {
            live.spoke_at = Some(world.now());
        }
        let retitled = kind == Kind::Info && self.titled(world, &id, &update.update);
        let subagent = self
            .rules
            .get(&harness)
            .and_then(|rules| rules.subagents.as_ref())
            .filter(|_| kind != Kind::Options)
            .and_then(|rules| subagents::subagent_of(rules, &update.update, said));
        let mut shown = self.learn_from(world, &id, kind, update.update);
        if let Some(subagent) = &subagent {
            subagents::stamp(&mut shown, subagent);
        }
        if kind == Kind::Info {
            self.person_title(&id, &mut shown);
        }
        self.prompts.echo(&id, &mut shown);
        let mut message = json!({ "sessionId": id.as_str(), "update": shown });
        if let Some(meta) = update.meta {
            message["_meta"] = meta;
        }
        if retitled {
            // The list tells the new title first (`index::Event::Retitled`), before the update goes
            // on: a client sees one order of the two.
            self.retitling.insert(id, message);
            return;
        }
        self.route(world, &id, kind, message, ended);
    }

    /// An update of a subagent's own session, to the watchers of the session that started it,
    /// under the subagent's id as the harness gave it (as its `subagent_update` named it). It is
    /// not learnt from: its turn is not the parent's, and its options are its own, not the
    /// person's picker, so they do not go on.
    fn subagent_update(&mut self, world: &mut World, parent: &SessionId, mut update: Update) {
        let kind = Kind::of(&update.update);
        if kind == Kind::Options {
            return;
        }
        if kind == Kind::SessionMessage
            && let Some(own) = self
                .live
                .get(parent)
                .map(|live| live.harness_session.clone())
        {
            rename(&mut update.update, &own, parent);
        }
        let mut message = json!({ "sessionId": update.session_id, "update": update.update });
        if let Some(meta) = update.meta {
            message["_meta"] = meta;
        }
        self.route(world, parent, kind, message, false);
    }

    /// A session's update, learnt from, on its way: to the client a replay is for, or to
    /// every watcher; a turn's end ends it.
    pub(super) fn route(
        &mut self,
        world: &mut World,
        id: &SessionId,
        kind: Kind,
        message: Value,
        ended: bool,
    ) {
        // A replay that ended (`replay_complete`) is over though the harness has not answered
        // yet: what it sends after is the session's own, as the resume's `state_update`.
        let replay = self
            .live
            .get(id)
            .and_then(|live| live.replay.filter(|_| !live.replay_joined));
        if let Some(Replay { to, tail }) = replay {
            let Some(to) = to else { return };
            if kind == Kind::ReplayComplete {
                self.end_replay(world, id, to, tail);
                return;
            }
            let placed = self.streams.counted(id, |stream| stream.record(message));
            // A tail's replay is held whole and cut at its end: only its newest part is sent.
            if let (Some(placed), None) = (placed, tail) {
                world.notify(to, super::feed::UPDATE, placed);
            }
            return;
        }
        if kind == Kind::ReplayComplete || self.trailed(world, id, kind, &message) {
            return;
        }
        if self.prompts.said_by_daemon(id, &message["update"]) {
            return;
        }
        self.emit(world, id, message, None);
        if ended {
            self.end_turn(world, id);
        }
    }

    /// What an update tells the sessions before it goes on: the turn's state, the session's
    /// options and commands (a title is [`Sessions::titled`]'s). Answers the update as clients
    /// get it.
    fn learn_from(
        &mut self,
        world: &mut World,
        id: &SessionId,
        kind: Kind,
        update: Value,
    ) -> Value {
        match kind {
            Kind::Options => {
                let harness = self.live.get_mut(id).map(|live| {
                    live.options = update["configOptions"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    live.harness.clone()
                });
                if let Some(harness) = harness {
                    self.learn(world, &harness, update.get("configOptions"));
                }
                let options = self.state_of(world, id)["configOptions"].take();
                json!({ "sessionUpdate": "config_option_update", "configOptions": options })
            }
            Kind::Commands => {
                let place = self.live.get_mut(id).map(|live| {
                    live.commands = update.get("availableCommands").cloned();
                    (live.harness.clone(), live.cwd.clone())
                });
                if let Some((harness, cwd)) = place {
                    self.learn_commands(world, (&harness, &cwd), update.get("availableCommands"));
                }
                update
            }
            Kind::State => {
                let running = update["state"]
                    .as_str()
                    .is_some_and(|state| state != "idle");
                if let Some(live) = self.live.get_mut(id) {
                    if let Some(background) = update["background"].as_array() {
                        live.background = background.len();
                    }
                    if live.background > 0 || running {
                        live.trailing = None;
                    }
                }
                if running {
                    // A turn the harness runs: it keeps the session, which stays there now.
                    self.keep(world, id);
                    self.begin_turn(world, id);
                    self.narrow(world, id);
                }
                update
            }
            Kind::UserMessage
            | Kind::UserMessageChunk
            | Kind::AgentMessage
            | Kind::AgentMessageChunk
            | Kind::AgentThought
            | Kind::AgentThoughtChunk
            | Kind::ToolCall
            | Kind::ToolCallChunk
            | Kind::Terminal
            | Kind::TerminalChunk
            | Kind::Plan
            | Kind::Info
            | Kind::ReplayComplete
            | Kind::SessionMessage
            | Kind::Other => update,
        }
    }

    /// A title the harness gave: the other machines hear it when it changed.
    /// A `session_info_update`'s title kept and told to the list (`Event::Titled`) when it is a
    /// new one; whether it was.
    fn titled(&mut self, world: &mut World, id: &SessionId, update: &Value) -> bool {
        let Some(title) = update["title"].as_str() else {
            return false;
        };
        let Some(live) = self.live.get_mut(id) else {
            return false;
        };
        if live.title.as_deref() == Some(title) {
            return false;
        }
        live.title = Some(title.to_owned());
        world.emit(machine::Event::Sessions(Event::Titled {
            session: id.clone(),
            title: title.to_owned(),
        }));
        true
    }

    /// History a harness sent after its replay's end, before any turn: it belongs to that
    /// replay, so it goes to the client the replay was for alone, at the end of the book.
    fn trailed(&mut self, world: &mut World, id: &SessionId, kind: Kind, message: &Value) -> bool {
        let Some(to) = self.live.get(id).and_then(|live| live.trailing) else {
            return false;
        };
        if !kind.of_history() {
            return false;
        }
        let placed = self
            .streams
            .counted(id, |stream| stream.extend_history(message.clone()));
        let watching = self
            .watching
            .get(&to)
            .is_some_and(|sessions| sessions.contains_key(id));
        if let (Some(placed), true) = (placed, watching) {
            world.notify(to, super::feed::UPDATE, placed);
        }
        true
    }
}

/// A `session_message` names its two ends by the harness's session ids; the one of a session a
/// client knows is said by the client's id (`harness` → `client`). A subagent's id is the
/// harness's on both sides already.
fn rename(update: &mut Value, harness: &str, client: &SessionId) {
    for key in ["senderSessionId", "recipientSessionId"] {
        if update[key].as_str() == Some(harness) {
            update[key] = Value::from(client.as_str());
        }
    }
}

/// The subagent session a `subagent_update` names, if this is one.
fn subagent_session(update: &Value) -> Option<&str> {
    (update["sessionUpdate"] == "subagent_update")
        .then(|| update["sessionId"].as_str())
        .flatten()
        .filter(|id| !id.is_empty())
}
