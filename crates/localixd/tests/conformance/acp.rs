//! The cases of what the daemon passes through for ACP v2 and of its rename: `session/options`
//! from the picker, `session/new`'s initial `configOptions` set in turn, `tool_call/cancel` and
//! `terminal/cancel` reaching the session's harness, a harness's form and link
//! (`elicitation/create`, `elicitation/complete`) put to a client that takes them, and
//! `_ai.localix/session/rename` kept and told.

use localixd_conformance::{Daemon, Failure, Outcome, ensure};
use serde_json::{Value, json};

/// `initialize` advertising the extension and taking forms and links, then a session in the
/// work folder; the session's id.
fn session(daemon: &mut Daemon) -> Result<Value, Failure> {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let capabilities = json!({ "elicitation": { "form": {}, "url": {} }, "_meta": localixd_contracts::meta::advertisement() });
    let init = json!({ "protocolVersion": 2, "capabilities": capabilities, "info": info });
    daemon.request("initialize", &init)?;
    let cwd = daemon.home().work().display().to_string();
    let made = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    let id = made["result"]["sessionId"].clone();
    ensure(id.is_string(), || format!("no session: {made}"))?;
    Ok(id)
}

/// `session/options` before and after a session: the picker naming the harness alone, then its
/// models as the session taught them; no session is made for it. Then `session/new` with initial
/// values: the model and the mode chosen, a model of a harness that is not there ignored.
pub(crate) fn session_options_and_initial_values(daemon: &mut Daemon) -> Outcome {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let init = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info });
    daemon.request("initialize", &init)?;
    let cwd = daemon.home().work().display().to_string();
    let ask = json!({ "cwd": cwd, "_meta": { "ai.localix/harness": { "id": "fake" } } });
    let before = daemon.request("session/options", &ask)?;
    ensure(
        before["result"]["configOptions"][0]["currentValue"] == "fake",
        || format!("before any session: {before}"),
    )?;
    let initial = json!([
        { "configId": "model", "type": "id", "value": "fake/smart" },
        { "configId": "model", "type": "id", "value": "elsewhere/smart" },
        { "configId": "mode", "type": "id", "value": "code" },
    ]);
    let made = daemon.request(
        "session/new",
        &json!({ "cwd": cwd, "mcpServers": [], "configOptions": initial }),
    )?;
    let options = &made["result"]["configOptions"];
    ensure(
        options[0]["currentValue"] == "fake/smart"
            && options
                .as_array()
                .into_iter()
                .flatten()
                .any(|option| option["configId"] == "mode" && option["currentValue"] == "code"),
        || format!("initial values not set: {made}"),
    )?;
    let after = daemon.request("session/options", &ask)?;
    ensure(
        after["result"]["configOptions"]
            .as_array()
            .is_some_and(|all| all.len() > 1),
        || format!("after a session: {after}"),
    )
}

/// `tool_call/cancel` and `terminal/cancel` reach the session's harness, and its answers come
/// back: taken in a session it has, `-32602` in one not open.
pub(crate) fn tool_and_terminal_cancel_passed(daemon: &mut Daemon) -> Outcome {
    let id = session(daemon)?;
    let tool = daemon.request(
        "tool_call/cancel",
        &json!({ "sessionId": id, "toolCallId": "call-1" }),
    )?;
    ensure(tool["result"] == json!({}), || format!("tool: {tool}"))?;
    let terminal = daemon.request(
        "terminal/cancel",
        &json!({ "sessionId": id, "terminalId": "term-1" }),
    )?;
    ensure(terminal["result"] == json!({}), || {
        format!("terminal: {terminal}")
    })?;
    let stray = daemon.request(
        "tool_call/cancel",
        &json!({ "sessionId": "6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03", "toolCallId": "call-1" }),
    )?;
    ensure(stray["error"]["code"] == -32602, || {
        format!("stray: {stray}")
    })
}

/// The fake's `ask` turn puts a form to the client; its answer is the harness's.
pub(crate) fn elicitation_form_answered(daemon: &mut Daemon) -> Outcome {
    let id = session(daemon)?;
    let prompt = json!({ "sessionId": id, "prompt": [{ "type": "text", "text": "ask" }] });
    daemon.request("session/prompt", &prompt)?;
    let asked = daemon.asked("elicitation/create")?;
    ensure(
        asked["params"]["mode"] == "form" && asked["params"]["sessionId"] == id,
        || format!("asked: {asked}"),
    )?;
    let answer = json!({ "action": "accept", "content": { "colour": "teal" } });
    daemon.answer(&asked["id"], "elicitation/create", &answer)?;
    idle(daemon)
}

/// The fake's `link` turn puts a link to the client, then completes it: the client is told.
pub(crate) fn elicitation_link_completed(daemon: &mut Daemon) -> Outcome {
    let id = session(daemon)?;
    let prompt = json!({ "sessionId": id, "prompt": [{ "type": "text", "text": "link" }] });
    daemon.request("session/prompt", &prompt)?;
    let asked = daemon.asked("elicitation/create")?;
    ensure(asked["params"]["mode"] == "url", || {
        format!("asked: {asked}")
    })?;
    daemon.answer(
        &asked["id"],
        "elicitation/create",
        &json!({ "action": "accept" }),
    )?;
    let complete = daemon.notified("elicitation/complete")?;
    ensure(
        complete["elicitationId"] == asked["params"]["elicitationId"],
        || format!("completed: {complete}"),
    )?;
    idle(daemon)
}

/// A rename of a session listed (given a turn): kept, the list told, answered, then the
/// session's watcher told.
pub(crate) fn session_renamed_told(daemon: &mut Daemon) -> Outcome {
    let id = session(daemon)?;
    crate::reopen::turn(daemon, &id, "hi")?;
    let renamed = daemon.request(
        "_ai.localix/session/rename",
        &json!({ "sessionId": id, "title": "Fix the checkout page" }),
    )?;
    ensure(renamed["result"] == json!({}), || {
        format!("renamed: {renamed}")
    })?;
    let told = daemon.notified("session/update")?;
    ensure(
        told["update"]["sessionUpdate"] == "session_info_update"
            && told["update"]["title"] == "Fix the checkout page",
        || format!("told: {told}"),
    )
}

/// Waits for the turn's end.
fn idle(daemon: &mut Daemon) -> Outcome {
    loop {
        let note = daemon.notified("session/update")?;
        if note["update"]["sessionUpdate"] == "state_update" && note["update"]["state"] == "idle" {
            return Ok(());
        }
    }
}

/// The cases this file holds.
const CASES: [&str; 5] = [
    "session_options_and_initial_values",
    "tool_and_terminal_cancel_passed",
    "elicitation_form_answered",
    "elicitation_link_completed",
    "session_renamed_told",
];

/// What of these cases' traces is noise (moments, the list's cursor, the prompt's key) and what
/// is an id (the session's, its folder, its stream's cursor, a link's id made of the harness's
/// session id, the number of a question the daemon puts).
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    CASES.contains(&case).then_some((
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
            "/params/elicitationId",
            "/result/sessionId",
            "/id",
        ],
    ))
}
