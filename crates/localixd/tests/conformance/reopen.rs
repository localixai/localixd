//! Opening a session with no need of its history (site/content/docs/protocol.md "Opening a session again",
//! the first row): a `session/resume` with no `replayFrom` gives every update from now on, and
//! nothing of the history before it.

use localixd_conformance::{Daemon, Outcome, ensure};
use serde_json::{Value, json};

/// What of these cases' traces is noise and what is an id or a temporary folder, renamed by first
/// appearance; `None` for the cases of other files.
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match case {
        "session_reopen_without_replay" => Some((NOISE, IDS)),
        _ => None,
    }
}

/// The moments a session was made, its turn changed and its updates came, and the list's cursor.
const NOISE: &[&str] = &[
    "/params/_meta/ai.localix~1at",
    "/params/session/updatedAt",
    "/params/session/_meta/ai.localix~1turn/since",
    "/params/cursor",
];

/// The session's ids, its folder, its messages' ids, a prompt's idempotency key (the daemon's own,
/// random) and its stream's cursors (a random epoch per daemon).
const IDS: &[&str] = &[
    "/params/cwd",
    "/params/sessionId",
    "/params/session/cwd",
    "/params/_meta/ai.localix~1cursor",
    "/params/update/messageId",
    "/params/update/_meta/ai.localix~1prompt/idempotencyKey",
    "/result/sessionId",
    "/result/messageId",
];

/// A session made, given one turn, left, and opened again with no `replayFrom`: the answer comes
/// with no `replay_complete` and none of the first turn's updates, and the next turn reaches the
/// client as it runs.
pub(crate) fn session_reopen_without_replay(daemon: &mut Daemon) -> Outcome {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let params = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info });
    daemon.request("initialize", &params)?;
    let cwd = daemon.home().work().display().to_string();
    let made = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    let id = made["result"]["sessionId"].clone();
    turn(daemon, &id, "say first")?;
    let closed = daemon.request("session/close", &json!({ "sessionId": id }))?;
    ensure(closed.get("result").is_some(), || {
        format!("not closed: {closed}")
    })?;
    let resume = json!({ "sessionId": id, "cwd": cwd, "mcpServers": [] });
    let opened = daemon.request("session/resume", &resume)?;
    ensure(opened.get("result").is_some(), || {
        format!("not opened: {opened}")
    })?;
    let before = sent_updates(daemon).len();
    turn(daemon, &id, "say second")?;
    let after: Vec<Value> = sent_updates(daemon).split_off(before);
    let texts: Vec<String> = after.iter().map(Value::to_string).collect();
    ensure(!texts.iter().any(|text| text.contains("first")), || {
        format!("the first turn came again: {texts:?}")
    })?;
    ensure(!after.iter().any(is_kind("replay_complete")), || {
        format!("a replay with no replayFrom: {texts:?}")
    })?;
    ensure(texts.iter().any(|text| text.contains("second")), || {
        format!("the next turn did not come: {texts:?}")
    })
}

/// Prompts `text` and waits for its turn to end (`state_update` `idle`). Shared by the cases
/// whose session must be listed: a session made enters the list at its first turn.
pub(crate) fn turn(daemon: &mut Daemon, id: &Value, text: &str) -> Outcome {
    let before = sent_updates(daemon).len();
    let prompt = json!({ "sessionId": id, "prompt": [{ "type": "text", "text": text }] });
    let answer = daemon.request("session/prompt", &prompt)?;
    ensure(answer.get("result").is_some(), || {
        format!("not prompted: {answer}")
    })?;
    // The turn may end before the answer or after it: what came is read from the trace.
    let ended = |note: &Value| is_kind("state_update")(note) && note["update"]["state"] == "idle";
    let mut updates = sent_updates(daemon).split_off(before);
    while !updates.iter().any(ended) {
        updates.push(daemon.notified("session/update")?);
    }
    Ok(())
}

fn is_kind(kind: &'static str) -> impl Fn(&Value) -> bool {
    move |note| note["update"]["sessionUpdate"] == kind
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
