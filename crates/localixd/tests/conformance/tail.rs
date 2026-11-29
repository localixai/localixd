//! Opening a session with its newest turns first (site/content/docs/protocol.md "Opening a session again", the
//! `_ai.localix/tail` row): `replayFrom: { type: '_ai.localix/tail', turns?, bytes? }` gives the
//! newest part of the history, then `replay_complete` with the cursor and `ai.localix/history`.
//!
//! The cases open a session that had no turn; a history with turns (a tail cut short, an `older`
//! mark) is a case of its own, still to write.

use localixd_conformance::{Daemon, Outcome, ensure};
use serde_json::{Value, json};

/// What of these cases' traces is noise and what is an id or a temporary folder, renamed by first
/// appearance; `None` for the cases of other files.
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match case {
        "session_open_from_tail" => Some((NOISE, IDS)),
        _ => None,
    }
}

/// The moments a session was made and its turn last changed.
const NOISE: &[&str] = &[
    "/params/_meta/ai.localix~1at",
    "/params/session/updatedAt",
    "/params/cursor",
];

/// The session's ids, its folder, and its stream's cursor (a random epoch per daemon).
const IDS: &[&str] = &[
    "/params/cwd",
    "/params/sessionId",
    "/params/session/cwd",
    "/params/_meta/ai.localix~1cursor",
    "/result/sessionId",
];

/// A session made, left, and opened with a tail of its newest turn: the answer, then
/// `replay_complete` carrying the stream's cursor and `ai.localix/history` `{ complete: true }`
/// with no `older`, as nothing is older than what was sent.
pub(crate) fn session_open_from_tail(daemon: &mut Daemon) -> Outcome {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let params = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info });
    daemon.request("initialize", &params)?;
    let cwd = daemon.home().work().display().to_string();
    let made = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    let id = made["result"]["sessionId"].clone();
    let closed = daemon.request("session/close", &json!({ "sessionId": id }))?;
    ensure(closed.get("result").is_some(), || {
        format!("not closed: {closed}")
    })?;
    let from = json!({ "type": "_ai.localix/tail", "turns": 1 });
    let resume = json!({ "sessionId": id, "cwd": cwd, "mcpServers": [], "replayFrom": from });
    let opened = daemon.request("session/resume", &resume)?;
    ensure(opened.get("result").is_some(), || {
        format!("not opened: {opened}")
    })?;
    // The history may come before the answer or after it: what came is read from the trace.
    let mut updates = sent_updates(daemon);
    if !updates.iter().any(is_complete) {
        updates.push(daemon.notified("session/update")?);
    }
    let end = updates
        .iter()
        .position(is_complete)
        .unwrap_or(updates.len());
    let kinds: Vec<Value> = updates
        .iter()
        .take(end + 1)
        .map(|note| note["update"]["sessionUpdate"].clone())
        .collect();
    let done = updates.get(end).cloned().unwrap_or_default();
    ensure(kinds == [json!("replay_complete")], || {
        format!("a session with no turn sent: {kinds:?}")
    })?;
    ensure(done["_meta"]["ai.localix/cursor"].is_string(), || {
        format!("no cursor: {done}")
    })?;
    let history = &done["_meta"]["ai.localix/history"];
    ensure(
        history["complete"] == true && history.get("older").is_none(),
        || format!("history: {done}"),
    )
}

fn is_complete(note: &Value) -> bool {
    note["update"]["sessionUpdate"] == "replay_complete"
}

/// The params of every `session/update` the daemon sent so far, in order.
fn sent_updates(daemon: &Daemon) -> Vec<Value> {
    daemon
        .trace()
        .lines(&[], &[])
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["msg"]["method"] == "session/update")
        .map(|line| line["msg"]["params"].clone())
        .collect()
}
