//! The cases of what a harness's definition says the daemon reads by path (D1): its
//! `unguardedModes` (`ai.localix/approvals: false` on those values of its mode option) and its
//! `subagents` (`ai.localix/subagent` on an update made by or launching a subagent). The fake
//! agent knows nothing of either; the case gives its definition the rules (`prepare`).

use localixd_conformance::{Daemon, Failure, Home, Outcome, ensure};
use serde_json::{Value, json};

const APPROVALS: &str = "session_options_mark_unguarded_modes";
const SUBAGENTS: &str = "session_updates_mark_subagents";

/// The fake's definition with `unguardedModes` (its mode `code`) or `subagents` (as its
/// `subagent` script marks them, `testkit/src/agent/subagent.rs`).
pub(crate) fn prepare(case: &str, home: &Home) -> Result<(), Failure> {
    let rules = match case {
        APPROVALS => "unguardedModes = [\"code\"]\n",
        SUBAGENTS => concat!(
            "[harness.subagents]\n",
            "parent = [\"_meta\", \"vendor.example/agent\", \"parent\"]\n",
            "launch = { field = [\"rawInput\", \"tool\"], is = [\"spawn_agent\"], ",
            "name = [\"rawInput\", \"agent\"] }\n",
            "report = { field = [\"rawInput\", \"tool\"], is = [\"agent_report\"], ",
            "text = [\"rawInput\", \"report\"] }\n",
            "background = { field = [\"rawOutput\", \"status\"], is = [\"running_in_background\"] }\n",
        ),
        _ => return Ok(()),
    };
    let config = home.path().join("harnesses.toml");
    let failed = |error: std::io::Error| Failure(format!("harnesses.toml: {error}"));
    let harnesses = std::fs::read_to_string(&config).map_err(failed)?;
    std::fs::write(&config, format!("{harnesses}{rules}")).map_err(failed)
}

fn initialized(daemon: &mut Daemon) -> Result<Value, Failure> {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let init = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info });
    daemon.request("initialize", &init)?;
    let cwd = daemon.home().work().display().to_string();
    let made = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    ensure(made["result"]["sessionId"].is_string(), || {
        format!("no session: {made}")
    })?;
    Ok(made)
}

/// `session/new`'s options mark the fake's mode `code` and no other value.
pub(crate) fn session_options_mark_unguarded_modes(daemon: &mut Daemon) -> Outcome {
    let answer = initialized(daemon)?;
    let options = answer["result"]["configOptions"].as_array().cloned();
    let mode = options
        .into_iter()
        .flatten()
        .find(|option| option["category"] == "mode")
        .unwrap_or_default();
    let marked: Vec<&Value> = mode["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|value| value["_meta"]["ai.localix/approvals"] == false)
        .map(|value| &value["value"])
        .collect();
    ensure(marked == [&json!("code")], || format!("marked: {mode}"))
}

/// A turn of the fake's `subagent` script: its launch, its subagent's call and report, and the
/// launch going on in the background, each marked; the fake's own `_meta` key never crosses.
pub(crate) fn session_updates_mark_subagents(daemon: &mut Daemon) -> Outcome {
    let made = initialized(daemon)?;
    let id = made["result"]["sessionId"].clone();
    let prompt = json!({ "sessionId": id, "prompt": [{ "type": "text", "text": "subagent" }] });
    daemon.request("session/prompt", &prompt)?;
    let mut updates = sent_updates(daemon);
    while !updates.iter().any(is_idle) {
        updates.push(daemon.notified("session/update")?);
    }
    let words: Vec<(Value, Value)> = updates
        .iter()
        .map(|note| &note["update"])
        .filter(|update| update["toolCallId"].is_string())
        .map(|update| {
            let meta = &update["_meta"];
            (
                update["toolCallId"].clone(),
                meta["ai.localix/subagent"].clone(),
            )
        })
        .collect();
    let expected = vec![
        (json!("agent-1"), json!({ "launch": { "name": "explore" } })),
        (json!("agent-1-read"), json!({ "parent": "agent-1" })),
        (
            json!("agent-1-report"),
            json!({ "parent": "agent-1", "report": "a.txt holds one line" }),
        ),
        (json!("agent-1"), json!({ "background": true })),
    ];
    ensure(words == expected, || format!("marked: {words:?}"))
}

fn is_idle(note: &Value) -> bool {
    note["update"]["sessionUpdate"] == "state_update" && note["update"]["state"] == "idle"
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

/// What of these cases' traces is noise (moments, the list's cursor, the prompt's key the
/// daemon made) and what is an id (the
/// session's, its folder, its stream's cursor).
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match case {
        APPROVALS | SUBAGENTS => Some((
            &[
                "/params/_meta/ai.localix~1at",
                "/params/session/updatedAt",
                "/params/session/_meta/ai.localix~1turn/since",
                "/params/update/_meta/ai.localix~1prompt/idempotencyKey",
                "/params/cursor",
            ],
            &[
                "/params/cwd",
                "/params/sessionId",
                "/params/session/cwd",
                "/params/_meta/ai.localix~1cursor",
                "/result/sessionId",
            ],
        )),
        _ => None,
    }
}
