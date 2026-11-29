//! A session opened by a daemon started anew on the same folder, as a plain ACP v1 client that
//! starts `localixd acp --embedded` for each command drives it (D5: sessions stay with the
//! agents). Both harnesses are the fake agent keeping its sessions in a file of its own, and only
//! those that had a turn (`FAKE_AGENT_KEEP_TURNED=1`), as the agents people run do: a session made,
//! moved and set but never prompted is gone for the harness's next process. The daemon makes it
//! anew in the same harness and folder with the options it had, under the same id, answers the
//! resume or load as any, and still lets it move until its first turn; once it had a turn the
//! harness resumes it itself, and one the harness lost after a turn is `-32002` naming the
//! daemon's id.

use localixd_conformance::{Daemon, Failure, Home, Outcome, acp_v1, ensure};
use localixd_contracts::ProtocolVersion;
use serde_json::{Value, json};

use crate::moves::{made, params, pick, prompt};

const CASE: &str = "session_reopened_by_a_new_daemon";

/// Where the second harness keeps its sessions: in the daemon's folder, removed by the case to
/// stand for a person deleting the session after its turn.
const OTHER_STATE: &str = "other-sessions.json";

/// Two harnesses, `fake` (the default) and `other`, each the fake agent with a file of its own
/// that keeps only sessions that had a turn.
pub(crate) fn prepare(case: &str, home: &Home) -> Result<(), Failure> {
    if case != CASE {
        return Ok(());
    }
    let fake = Value::from(localixd_conformance::fake_agent().display().to_string());
    let entry = |id: &str, name: &str| {
        let state = Value::from(
            home.path()
                .join(format!("{id}-sessions.json"))
                .display()
                .to_string(),
        );
        format!(
            "[[harness]]\nid = \"{id}\"\nname = \"{name}\"\nargv = [{fake}]\n\
             env = {{ FAKE_AGENT_STATE = {state}, FAKE_AGENT_KEEP_TURNED = \"1\" }}\n"
        )
    };
    let harnesses = format!(
        "default = \"fake\"\n\n{}\n{}",
        entry("fake", "Fake"),
        entry("other", "Other")
    );
    std::fs::write(home.path().join("harnesses.toml"), harnesses)
        .map_err(|error| Failure(format!("harnesses.toml: {error}")))
}

/// A new daemon on the same folder, and a plain v1 client's `initialize` to it.
fn again(daemon: &mut Daemon) -> Outcome {
    daemon.restart()?;
    hello(daemon)
}

fn hello(daemon: &mut Daemon) -> Outcome {
    let request = acp_v1::InitializeRequest::new(ProtocolVersion::V1)
        .client_info(acp_v1::Implementation::new("localixd-conformance", "0"));
    daemon.request("initialize", &params(&request)?)?;
    Ok(())
}

/// The current value of the option `id` in an answer's `configOptions`.
fn current(answer: &Value, id: &str) -> Value {
    answer["result"]["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|option| option["id"] == id)
        .map_or(Value::Null, |option| option["currentValue"].clone())
}

/// Made in `fake` and left; then each step a daemon of its own, as a client that starts one per
/// command: resumed (made anew in `fake`) and moved to `other` with `other/smart`, as a session
/// with no turn still may be; resumed (made anew in `other`) and set to mode `code`; loaded with
/// both kept (made anew again) and prompted; resumed by `other` itself; refused once `other` lost
/// it.
pub(crate) fn session_reopened_by_a_new_daemon(daemon: &mut Daemon) -> Outcome {
    hello(daemon)?;
    let cwd = crate::v1::work(daemon);
    let (session, _) = made(daemon, &cwd)?;
    again(daemon)?;
    let resume = acp_v1::ResumeSessionRequest::new(session.clone(), &cwd);
    let resumed = daemon.request("session/resume", &params(&resume)?)?;
    ensure(current(&resumed, "model") == "fake/fast", || {
        format!("resumed in its harness: {resumed}")
    })?;
    pick(daemon, &session, "other", "other/fast")?;
    pick(daemon, &session, "other/smart", "other/smart")?;
    again(daemon)?;
    let resumed = daemon.request("session/resume", &params(&resume)?)?;
    ensure(current(&resumed, "model") == "other/smart", || {
        format!("resumed with its model: {resumed}")
    })?;
    let set_mode = acp_v1::SetSessionModeRequest::new(session.clone(), "code");
    let set = daemon.request("session/set_mode", &params(&set_mode)?)?;
    ensure(set.get("result").is_some(), || format!("set_mode: {set}"))?;
    again(daemon)?;
    let load = acp_v1::LoadSessionRequest::new(session.clone(), &cwd);
    let loaded = daemon.request("session/load", &params(&load)?)?;
    ensure(
        current(&loaded, "model") == "other/smart" && current(&loaded, "mode") == "code",
        || format!("loaded with its model and mode: {loaded}"),
    )?;
    prompt(daemon, &session)?;
    again(daemon)?;
    let resumed = daemon.request("session/resume", &params(&resume)?)?;
    ensure(current(&resumed, "model") == "other/smart", || {
        format!("resumed by its harness: {resumed}")
    })?;
    let state = daemon.home().path().join(OTHER_STATE);
    std::fs::remove_file(&state).map_err(|error| Failure(format!("{OTHER_STATE}: {error}")))?;
    again(daemon)?;
    let refused = daemon.request("session/resume", &params(&resume)?)?;
    ensure(
        refused["error"]["code"] == -32002
            && refused["error"]["data"] == json!({ "sessionId": session }),
        || format!("a session lost after its turn: {refused}"),
    )
}

/// What of this case's trace is noise and what is a random id; `None` for another case.
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    (case == CASE).then_some((NOISE, IDS))
}

/// The moments a session's stream and turn carry.
const NOISE: &[&str] = &["/params/_meta/ai.localix~1at", "/params/update/updatedAt"];

/// The session's id and folder wherever they appear, its stream's cursor (a random epoch per
/// daemon), its messages' ids and the key the daemon gives a prompt.
const IDS: &[&str] = &[
    "/params/cwd",
    "/params/_meta/ai.localix~1cursor",
    "/params/update/messageId",
    "/params/sessionId",
    "/result/sessionId",
    "/error/data/sessionId",
    "/params/update/_meta/ai.localix~1prompt/idempotencyKey",
];
