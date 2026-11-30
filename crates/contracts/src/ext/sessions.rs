//! A session's title and history, and the session list's changes.

use serde::{Deserialize, Serialize};

use crate::ids::{HarnessId, SessionId};
use crate::stream::{Cursor, HistoryMark, TailBounds};
use crate::wire::{Meta, SafeInt, True, chars_within, present, text};

/// One line, trimmed, 1 to 200 characters.
fn title(text: &str) -> Option<&str> {
    let kept = text.trim();
    (chars_within(kept, 1, 200) && !kept.contains(['\n', '\r'])).then_some(kept)
}

text!(
    /// A title a person gives a session.
    SessionTitle,
    "a session title",
    title
);

/// `_ai.localix/session/rename`'s params: kept by the daemon over any title its harness gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct SessionRenameParams {
    /// The session.
    pub session_id: SessionId,
    /// Its new title.
    pub title: SessionTitle,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/session/history`'s params: a page older than `before`, within tail bounds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct SessionHistoryParams {
    /// The session.
    pub session_id: SessionId,
    /// The mark a tail or an earlier page gave.
    pub before: HistoryMark,
    /// How much of the history.
    #[serde(flatten)]
    pub bounds: TailBounds,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/session/history`'s result: oldest first, as the harness's replay had them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct SessionHistoryResult {
    /// Where the page before this one is read; absent when nothing older is kept.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub older: Option<HistoryMark>,
    /// False when the daemon keeps only the newest part of the history.
    pub complete: bool,
    /// Each an ACP v2 `SessionUpdate`, as `session/update` carries it in `update`.
    pub updates: Vec<Meta>,
    /// The history the mark was in is no longer kept: open the session again.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub expired: Option<True>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// A session as `session/list` gives it. Its `_meta` carries `ai.localix/harness` and
/// `ai.localix/turn`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct SessionEntry {
    /// Our id.
    pub session_id: SessionId,
    /// Its folder.
    pub cwd: String,
    /// Its title (`.nullish()`: `null` is none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its last activity, ISO 8601 (`.nullish()`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// ACP's extension space (`.nullish()`).
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// What happened to a session, for a client to patch its list without reading it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionOp {
    /// A session a client could list was made.
    Created,
    /// What a list shows of it changed.
    Updated,
    /// It was deleted (no `session`).
    Deleted,
}

/// `_ai.localix/sessions/changed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct SessionsChanged {
    /// What happened.
    pub op: SessionOp,
    /// To which session.
    pub session_id: SessionId,
    /// The session as `session/list` would give it now; absent for `deleted`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub session: Option<SessionEntry>,
    /// The list's place after this change.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cursor: Option<Cursor>,
}

/// `_ai.localix/session/terminal`: a command's output for a v1 client, whose schema has no
/// update kind for it. Sent only to a client that advertised `ai.localix/terminals` (D3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct SessionTerminal {
    /// The session.
    pub session_id: SessionId,
    /// An ACP v2 `terminal_update` or `terminal_output_chunk`, as the harness sent it.
    pub update: Meta,
    /// The `session/update`'s own: its `ai.localix/cursor` and `ai.localix/at`.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/session/state`: what runs in a session, for a v1 client, whose schema has no
/// `state_update`: an ACP v2 `state_update` of the session (or of a subagent's own session passed
/// to the client), its fields as the harness sent them. Sent only to a client that advertised
/// `ai.localix/state` (D3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    /// The session.
    pub session_id: SessionId,
    /// v2's foreground state, open as v2 has it: `running`, `idle`, `requires_action`,
    /// `unknown`, or another, passed on as said; the daemon reads none of it here.
    pub state: String,
    /// The reason the foreground work ended, on an `idle`, as said.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    /// The work running beside the foreground, as a whole snapshot: v2's `BackgroundWork` items
    /// unchanged (`terminal`, `tool_call`, `subagent`, a `_` kind). Absent when the harness does
    /// not report it, which is not that nothing runs; `[]` is that nothing runs.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Vec<Meta>>,
    /// The `session/update`'s own: its `ai.localix/cursor` and `ai.localix/at`.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/sessions/pending`: one harness's first read ended, whole or failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct SessionsPending {
    /// The list's place then.
    pub cursor: Cursor,
    /// What is still read of what the device may list; empty when none is left.
    pub pending: Vec<HarnessId>,
    /// The harnesses the device may list whose first read failed, and why; absent when none
    /// did. Each is read again by the next list or event that wants it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub failed: Option<Vec<SessionsReadFailure>>,
}

/// A harness whose list could not be read: the error its read ended with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct SessionsReadFailure {
    /// The harness.
    pub harness: HarnessId,
    /// The JSON-RPC error code the read ended with (the harness's own, or the daemon's when it
    /// was not started or its answer was not a page of sessions).
    pub code: SafeInt,
    /// What the error said.
    pub message: String,
}

/// `_ai.localix/sessions/since`'s params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct SessionsSinceParams {
    /// A `session/list` or `_ai.localix/sessions/changed` cursor.
    pub cursor: Cursor,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/sessions/since`'s result: the last change per session after the cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct SessionsSinceResult {
    /// The changes.
    pub changes: Vec<SessionsChanged>,
    /// The list's place now.
    pub cursor: Cursor,
    /// The changes are no longer kept, or the cursor is of another run: read the list again.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub reset: Option<True>,
    /// The harnesses still being read for the first time; absent when none is.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pending: Option<Vec<HarnessId>>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

crate::wire::objects!(
    SessionRenameParams,
    SessionHistoryParams,
    SessionHistoryResult,
    SessionEntry,
    SessionsChanged,
    SessionState,
    SessionTerminal,
    SessionsPending,
    SessionsReadFailure,
    SessionsSinceParams,
    SessionsSinceResult,
);
