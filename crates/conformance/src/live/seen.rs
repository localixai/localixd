//! What the daemon's notifications told the live check, each parsed into its typed form (a
//! failure is a finding): how many updates of each kind came, the tool calls and questions, and
//! the turn under way, from its prompt to its first agent chunk and its end (`state_update` idle
//! in v2; in v1 the prompt's answer, [`Seen::finished`]). A `session/update` is parsed as the
//! version the connection speaks types it.

use super::finding::{FindingKind, Findings};
use crate::{Version, acp_v1};
use localixd_contracts::acp::{
    CLIENT_METHOD_NAMES, CancelRequestNotification, ContentBlock, PROTOCOL_LEVEL_METHOD_NAMES,
    SessionUpdate, StateUpdate, UpdateSessionNotification,
};
use localixd_contracts::ext::notifications::{
    AccessChangedNote, FilesChangedNote, HarnessesChangedNote, Notify, SessionGapNote,
    SessionsChangedNote, SessionsPendingNote, UsageChangedNote,
};
use localixd_contracts::ext::sessions::SessionsPending;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// How much of the agent's text a turn keeps for the report.
const TEXT_KEPT: usize = 160;

/// One turn as it went, from the moment its prompt was sent.
#[derive(Debug, Clone)]
pub(crate) struct Turn {
    started: Instant,
    answered: bool,
    running: bool,
    /// When its first `agent_message_chunk` came.
    pub(crate) first_chunk: Option<Duration>,
    /// When it ended (`state_update` idle).
    pub(crate) ended: Option<Duration>,
    /// Why it ended, as the idle update says it.
    pub(crate) stop_reason: Option<String>,
    /// The start of what the agent said.
    pub(crate) text: String,
}

/// Everything the notifications told so far.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    /// Updates by their kind (`sessionUpdate`).
    pub(crate) updates: BTreeMap<String, u32>,
    /// The tool calls, by id.
    pub(crate) tool_calls: BTreeSet<String>,
    /// The questions the daemon put (permissions and others).
    pub(crate) asks: u32,
    /// The last `_ai.localix/sessions/pending` told: what of the list is still read.
    pub(crate) pending: Option<SessionsPending>,
    turn: Option<Turn>,
    /// The version whose types a `session/update` is read as.
    version: Version,
}

impl Seen {
    /// Nothing seen yet on a connection speaking `version`.
    pub(crate) fn new(version: Version) -> Self {
        Self {
            version,
            ..Self::default()
        }
    }

    /// v1: the turn's prompt was answered, which ends the turn, for `stop` (ACP v1 prompt turn).
    pub(crate) fn finished(&mut self, stop: String) {
        if let Some(turn) = &mut self.turn {
            turn.ended.get_or_insert_with(|| turn.started.elapsed());
            turn.stop_reason = Some(stop);
        }
    }

    /// A turn starts now: its prompt is about to go.
    pub(crate) fn begin(&mut self) {
        self.turn = Some(Turn {
            started: Instant::now(),
            answered: false,
            running: false,
            first_chunk: None,
            ended: None,
            stop_reason: None,
            text: String::new(),
        });
    }

    /// The turn's prompt was answered (in v2 an answer names the message; the turn goes on).
    pub(crate) fn answered(&mut self) {
        if let Some(turn) = &mut self.turn {
            turn.answered = true;
        }
    }

    /// Whether the turn under way has ended.
    pub(crate) fn ended(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.ended.is_some())
    }

    /// The turn, taken.
    pub(crate) fn take(&mut self) -> Option<Turn> {
        self.turn.take()
    }

    /// A notification of `method`, the whole `message`.
    pub(crate) fn note(&mut self, method: &str, message: &Value, findings: &mut Findings) {
        let params = &message["params"];
        if method == CLIENT_METHOD_NAMES.session_update {
            let parsed = match self.version {
                Version::V2 => serde_json::from_value::<UpdateSessionNotification>(params.clone())
                    .map(|note| self.update(&note.update)),
                Version::V1 => {
                    serde_json::from_value::<acp_v1::SessionNotification>(params.clone())
                        .map(|note| self.update_v1(&note.update))
                }
            };
            match parsed {
                Ok(()) => {}
                Err(error) => {
                    findings.add(
                        FindingKind::Parse,
                        format!("{method}: {error}"),
                        Some(message),
                    );
                }
            }
            return;
        }
        let parsed = if method == PROTOCOL_LEVEL_METHOD_NAMES.cancel_request {
            Some(serde_json::from_value::<CancelRequestNotification>(params.clone()).map(drop))
        } else if method == SessionsPendingNote::NAME {
            let told = serde_json::from_value::<SessionsPending>(params.clone());
            Some(told.map(|told| self.pending = Some(told)))
        } else {
            ours(method, params)
        };
        match parsed {
            Some(Err(error)) => {
                findings.add(
                    FindingKind::Parse,
                    format!("{method}: {error}"),
                    Some(message),
                );
            }
            None if method.starts_with("_ai.localix/") => {
                let detail = format!("{method}: a notification our contract does not name");
                findings.add(FindingKind::Parse, detail, Some(message));
            }
            // Parsed; or another of ACP's notifications, whose schema check is all there is to it.
            Some(Ok(())) | None => {}
        }
    }

    /// A v2 update: counted, and the turn's state followed.
    fn update(&mut self, update: &SessionUpdate) {
        let mut tool = None;
        if let SessionUpdate::ToolCallUpdate(call) = update {
            tool = Some(call.tool_call_id.to_string());
        }
        let mut chunk = None;
        if let SessionUpdate::AgentMessageChunk(said) = update {
            let text = if let ContentBlock::Text(text) = &said.content {
                text.text.clone()
            } else {
                String::new()
            };
            chunk = Some(text);
        }
        self.told(kind_of(update), tool, chunk);
        let Some(turn) = &mut self.turn else { return };
        if let SessionUpdate::StateUpdate(state) = update {
            if let StateUpdate::Running(_) = state {
                turn.running = true;
            }
            // An idle before the turn ran or was answered is the session's before the prompt.
            if let StateUpdate::Idle(idle) = state
                && (turn.running || turn.answered)
                && turn.ended.is_none()
            {
                turn.ended = Some(turn.started.elapsed());
                turn.stop_reason = serde_json::to_value(idle)
                    .ok()
                    .and_then(|value| value["stopReason"].as_str().map(ToOwned::to_owned));
            }
        }
    }
}

impl Seen {
    /// A v1 update: counted; v1 has no turn state, its prompt's answer ends a turn.
    fn update_v1(&mut self, update: &acp_v1::SessionUpdate) {
        let mut tool = None;
        if let acp_v1::SessionUpdate::ToolCall(call) = update {
            tool = Some(call.tool_call_id.to_string());
        }
        if let acp_v1::SessionUpdate::ToolCallUpdate(call) = update {
            tool = Some(call.tool_call_id.to_string());
        }
        let mut chunk = None;
        if let acp_v1::SessionUpdate::AgentMessageChunk(said) = update {
            let text = if let acp_v1::ContentBlock::Text(text) = &said.content {
                text.text.clone()
            } else {
                String::new()
            };
            chunk = Some(text);
        }
        self.told(kind_of(update), tool, chunk);
    }

    /// An update of `kind`, naming the tool call `tool`, or an agent chunk of text `chunk`.
    fn told(&mut self, kind: String, tool: Option<String>, chunk: Option<String>) {
        *self.updates.entry(kind).or_default() += 1;
        if let Some(tool) = tool {
            self.tool_calls.insert(tool);
        }
        let (Some(turn), Some(text)) = (&mut self.turn, chunk) else {
            return;
        };
        turn.first_chunk
            .get_or_insert_with(|| turn.started.elapsed());
        let room = TEXT_KEPT.saturating_sub(turn.text.chars().count());
        turn.text.extend(text.chars().take(room));
    }
}

/// An update's kind as its typed value writes it, so a count never rests on a hand-read tag.
fn kind_of(update: &impl serde::Serialize) -> String {
    serde_json::to_value(update)
        .ok()
        .and_then(|value| value["sessionUpdate"].as_str().map(ToOwned::to_owned))
        .unwrap_or_default()
}

/// A notification of ours parsed into its type: `None` when no notification of ours has the name.
fn ours(method: &str, params: &Value) -> Option<Result<(), serde_json::Error>> {
    fn parse<N: Notify>(method: &str, params: &Value) -> Option<Result<(), serde_json::Error>> {
        (method == N::NAME).then(|| serde_json::from_value::<N::Params>(params.clone()).map(drop))
    }
    parse::<SessionsChangedNote>(method, params)
        .or_else(|| parse::<UsageChangedNote>(method, params))
        .or_else(|| parse::<HarnessesChangedNote>(method, params))
        .or_else(|| parse::<SessionGapNote>(method, params))
        .or_else(|| parse::<AccessChangedNote>(method, params))
        .or_else(|| parse::<FilesChangedNote>(method, params))
}
