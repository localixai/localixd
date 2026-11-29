//! A prompt's way through the fake agent (TypeScript `fake-agent.ts`): inserted once its
//! session's lane is free (the user message, then the answer), its turn run after the answer is
//! on its way (`running`, the script's updates, then `idle`), and a resume's replay of the
//! history, which holds the turn's updates until it ends. A v1 agent says every update through
//! its lane (`v1`) and answers the prompt with the turn's end.

use super::abort::Abort;
use super::error::RpcError;
use super::lane::{Active, Lane};
use super::script::{self, Stop};
use super::store::{Entry, Role, Shared, moment};
use super::{Agent, Quirk};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::oneshot;

/// A running turn: its session, its number there, and what it has said so far.
pub(super) struct Turn {
    pub(super) agent: Rc<Agent>,
    pub(super) session: Shared,
    /// The session's id, as the turn's messages name it.
    pub(super) id: String,
    /// The turn's number in its session, so every message it sends has an id of its own.
    pub(super) number: usize,
    /// How many messages the turn has begun, for their ids.
    pub(super) messages: Cell<usize>,
    /// Raised by `session/cancel`; it withdraws the turn's open questions.
    pub(super) abort: Abort,
    /// Work that goes on after the turn, listed when it ends (`state_update.background`).
    pub(super) background: RefCell<Option<Value>>,
    /// Told the idle update that ends the turn, after it was sent: a v1 prompt's answer waits on
    /// it (ACP v1 prompt turn: the answer ends the turn).
    pub(super) ended: RefCell<Option<oneshot::Sender<Value>>>,
}

impl Turn {
    /// Sends an update once no replay of the session is under way.
    pub(super) async fn send(&self, update: Value) -> Result<(), RpcError> {
        self.agent.held(&self.id).await;
        self.agent.update(&self.id, update).await
    }

    /// A message id unique to the turn: `<session>-<turn>-<kind><n>`.
    pub(super) fn id_of(&self, kind: char) -> String {
        let made = self.messages.get() + 1;
        self.messages.set(made);
        format!("{}-{}-{kind}{made}", self.id, self.number)
    }
}

/// A prompt's turn, started once its answer is queued.
pub(super) type Start = Pin<Box<dyn Future<Output = ()>>>;

/// The idle update that ends a prompt's turn, once it was sent; closed when the turn ended
/// without one (the connection gone).
pub(super) type Ended = oneshot::Receiver<Value>;

impl Agent {
    /// The lane of `id`, made when it has none.
    pub(super) fn lane(&self, id: &str) -> Rc<RefCell<Lane>> {
        Rc::clone(self.lanes.borrow_mut().entry(id.to_owned()).or_default())
    }

    /// Waits until no replay of the session is under way.
    pub(super) async fn held(&self, id: &str) {
        let replay = self.replays.borrow().get(id).cloned();
        if let Some(replay) = replay {
            replay.wait().await;
        }
    }

    /// Sends `session/update` for the session; a v1 agent says it in v1's shapes, as none, one
    /// or several updates (`v1`).
    pub(super) async fn update(&self, id: &str, change: Value) -> Result<(), RpcError> {
        if !self.options.has(Quirk::V1) {
            let params = json!({ "sessionId": id, "update": change });
            return self.peer.notify("session/update", params).await;
        }
        let replaying = self.replays.borrow().contains_key(id);
        for params in self.v1.said(id, &change, replaying) {
            self.peer.notify("session/update", params).await?;
        }
        Ok(())
    }

    /// Writes the store to its file, when it has one.
    pub(super) async fn persist(&self) -> Result<(), RpcError> {
        let Some(path) = &self.options.state else {
            return Ok(());
        };
        let text = self
            .store
            .borrow()
            .text(self.options.has(Quirk::KeepTurned));
        tokio::fs::write(path, text)
            .await
            .map_err(|error| RpcError::other(format!("{path}: {error}")))
    }

    /// Inserts a prompt once its session's lane is free: the user message, then its turn, to be
    /// started after the answer, and where the turn's end is told.
    pub(super) async fn insert(
        self: &Rc<Self>,
        session: &Shared,
        prompt: &[Value],
    ) -> Result<(String, Start, Ended), RpcError> {
        let id = session.borrow().id.clone();
        let lane = self.lane(&id);
        let taken = lane.borrow_mut().take();
        let active = taken.get().await?;
        let text = text_of(prompt);
        let (number, message_id) = {
            let mut session = session.borrow_mut();
            let users = session
                .history
                .iter()
                .filter(|entry| entry.role == Role::User);
            let number = users.count() + 1;
            let message_id = format!("{id}-{number}-u");
            let entry = Entry {
                role: Role::User,
                text: text.clone(),
                message_id: Some(message_id.clone()),
            };
            Rc::make_mut(&mut session.history).push(entry);
            (number, message_id)
        };
        let said =
            json!({ "sessionUpdate": "user_message", "messageId": message_id, "content": prompt });
        if let Err(error) = self.update(&id, said).await {
            lane.borrow_mut().release();
            return Err(error);
        }
        let (told, ended) = oneshot::channel();
        let turn = Turn {
            agent: Rc::clone(self),
            session: Rc::clone(session),
            id,
            number,
            messages: Cell::new(0),
            abort: active.abort.clone(),
            background: RefCell::new(None),
            ended: RefCell::new(Some(told)),
        };
        let agent = Rc::clone(self);
        let start = Box::pin(async move { agent.run(turn, text, active, lane).await });
        Ok((message_id, start, ended))
    }

    /// Runs an inserted prompt's turn: `running`, the script's updates, then `idle`.
    async fn run(
        self: Rc<Self>,
        turn: Turn,
        text: String,
        active: Active,
        lane: Rc<RefCell<Lane>>,
    ) {
        // A failure here is the connection gone; the turn ends with it, as a real agent's would.
        let _gone = self.turn(&turn, &text, &active).await;
        lane.borrow_mut().release();
    }

    async fn turn(&self, turn: &Turn, text: &str, active: &Active) -> Result<(), RpcError> {
        let running = json!({ "sessionUpdate": "state_update", "state": "running" });
        self.update(&turn.id, running).await?;
        let mut idle = json!({ "sessionUpdate": "state_update", "state": "idle" });
        match script::run(turn, text).await {
            Ok(Stop::Cancelled) => idle["stopReason"] = "cancelled".into(),
            Ok(Stop::EndTurn) if active.abort.aborted() => idle["stopReason"] = "cancelled".into(),
            Ok(Stop::EndTurn) => {
                idle["stopReason"] = "end_turn".into();
                if let Some(background) = turn.background.borrow_mut().take() {
                    idle["background"] = background;
                }
            }
            Err(error) => {
                idle["stopReason"] = "error".into();
                idle["error"] = error.to_json();
            }
        }
        turn.session.borrow_mut().updated_at = now();
        self.persist().await?;
        self.held(&turn.id).await;
        self.update(&turn.id, idle.clone()).await?;
        if let Some(told) = turn.ended.borrow_mut().take() {
            // Nobody waits on a v2 turn's end; its prompt was answered when it was inserted.
            let _unheard = told.send(idle);
        }
        Ok(())
    }

    /// Sends the session's history as whole messages, then `replay_complete`, holding its turn's
    /// updates until then, as v2 asks of a resume with `replayFrom`.
    pub(super) async fn replay(&self, session: &Shared) -> Result<(), RpcError> {
        let id = session.borrow().id.clone();
        let done = Abort::default();
        self.replays.borrow_mut().insert(id.clone(), done.clone());
        let replayed = self.replayed(&id, session).await;
        self.replays.borrow_mut().remove(&id);
        done.abort();
        replayed
    }

    async fn replayed(&self, id: &str, session: &Shared) -> Result<(), RpcError> {
        let history = Rc::clone(&session.borrow().history);
        let mut entries: Vec<(usize, &Entry)> = history.iter().enumerate().collect();
        // A harness that answers before it has sent all of its history sends the last entry late.
        let late = if self.options.has(Quirk::TrailReplay) {
            entries.pop()
        } else {
            None
        };
        for (index, entry) in entries {
            if let Some(gap) = self.options.replay_gap {
                tokio::time::sleep(gap).await;
            }
            self.update(id, said(id, index, entry)).await?;
        }
        self.update(id, json!({ "sessionUpdate": "replay_complete" }))
            .await?;
        if let Some((index, entry)) = late {
            let peer = Rc::clone(&self.peer);
            let params = json!({ "sessionId": id, "update": said(id, index, entry) });
            tokio::task::spawn_local(async move {
                tokio::time::sleep(Duration::from_millis(5)).await;
                // The connection may be gone by then; the late entry goes with it.
                let _gone = peer.notify("session/update", params).await;
            });
        }
        Ok(())
    }
}

/// A history entry as a replay sends it: a whole message.
fn said(id: &str, index: usize, entry: &Entry) -> Value {
    let message_id = entry
        .message_id
        .clone()
        .unwrap_or_else(|| format!("{id}-h{index}"));
    let kind = match entry.role {
        Role::User => "user_message",
        Role::Agent => "agent_message",
    };
    json!({
        "sessionUpdate": kind,
        "messageId": message_id,
        "content": [{ "type": "text", "text": entry.text }],
    })
}

/// A prompt's text: its text blocks, and `[<type>]` for every other block.
fn text_of(prompt: &[Value]) -> String {
    prompt
        .iter()
        .map(|block| match block["type"].as_str() {
            Some("text") => block["text"].as_str().unwrap_or_default().to_owned(),
            other => format!("[{}]", other.unwrap_or("undefined")),
        })
        .collect()
}

/// Now, as `toISOString` writes it.
fn now() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    moment(millis)
}
