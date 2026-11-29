//! A plain ACP v1 client (no `ai.localix/harness` pick, no extension advertised) moving a session
//! to another harness through the model picker before its first turn, as ACP's session config
//! options let any client: the select offers the values the daemon takes, a value of another
//! harness moves the session there under the same id, and the turn runs there. The second harness
//! is the fake agent again under another id (`other`), so its models are the fake's.

use localixd_conformance::{Daemon, Failure, Home, Outcome, acp_v1, ensure};
use localixd_contracts::ProtocolVersion;
use serde_json::Value;

const CASE: &str = "session_moved_by_a_plain_client";

/// The case's second harness: the fake agent again, as `other`, after the default `fake`.
pub(crate) fn prepare(case: &str, home: &Home) -> Result<(), Failure> {
    if case != CASE {
        return Ok(());
    }
    let config = home.path().join("harnesses.toml");
    let failed = |error: std::io::Error| Failure(format!("harnesses.toml: {error}"));
    let harnesses = std::fs::read_to_string(&config).map_err(failed)?;
    let fake = harnesses
        .lines()
        .find(|line| line.starts_with("argv = "))
        .unwrap_or_default()
        .to_owned();
    let other = format!("{harnesses}\n[[harness]]\nid = \"other\"\nname = \"Other\"\n{fake}\n");
    std::fs::write(&config, other).map_err(failed)
}

pub(crate) fn params(request: &impl serde::Serialize) -> Result<Value, Failure> {
    serde_json::to_value(request).map_err(|error| Failure(error.to_string()))
}

/// Every value of the session's model select, its groups flattened.
pub(crate) fn models(answer: &Value) -> Vec<String> {
    let options = answer["result"]["configOptions"].as_array();
    let model = options
        .into_iter()
        .flatten()
        .find(|option| option["id"] == "model");
    let groups = model.and_then(|model| model["options"].as_array());
    let values = groups
        .into_iter()
        .flatten()
        .flat_map(|group| group["options"].as_array().into_iter().flatten());
    values
        .filter_map(|option| option["value"].as_str().map(str::to_owned))
        .collect()
}

/// `session/new` in the work folder: the session's id and the answer.
pub(crate) fn made(daemon: &mut Daemon, cwd: &str) -> Result<(String, Value), Failure> {
    let made = daemon.request(
        "session/new",
        &params(&acp_v1::NewSessionRequest::new(cwd))?,
    )?;
    let session = made["result"]["sessionId"].as_str().unwrap_or_default();
    ensure(!session.is_empty(), || format!("session/new: {made}"))?;
    Ok((session.to_owned(), made))
}

/// Picks `value` in the model select and checks `current` is the one now chosen.
pub(crate) fn pick(
    daemon: &mut Daemon,
    session: &str,
    value: &str,
    current: &str,
) -> Result<Value, Failure> {
    let set = acp_v1::SetSessionConfigOptionRequest::new(session.to_owned(), "model", value);
    let answer = daemon.request("session/set_config_option", &params(&set)?)?;
    let options = answer["result"]["configOptions"].as_array();
    let chosen = options
        .into_iter()
        .flatten()
        .find(|option| option["id"] == "model")
        .map(|model| model["currentValue"].clone());
    ensure(chosen == Some(current.into()), || {
        format!("session/set_config_option {value}: {answer}")
    })?;
    Ok(answer)
}

/// A prompt answered at its turn's end, then the select offers the session's harness alone.
pub(crate) fn prompt(daemon: &mut Daemon, session: &str) -> Outcome {
    let prompt = acp_v1::PromptRequest::new(session.to_owned(), vec!["say hi".into()]);
    let answer = daemon.request("session/prompt", &params(&prompt)?)?;
    ensure(answer["result"]["stopReason"] == "end_turn", || {
        format!("session/prompt: {answer}")
    })
}

/// The first session moves to `other` (its models not known yet: the harness alone is offered),
/// then runs a turn there; the second, made after `other` reported its models, moves there by
/// one of them, which is set, then runs a turn; a value of another harness after a turn is
/// refused `-32602`.
pub(crate) fn session_moved_by_a_plain_client(daemon: &mut Daemon) -> Outcome {
    let request = acp_v1::InitializeRequest::new(ProtocolVersion::V1)
        .client_info(acp_v1::Implementation::new("localixd-conformance", "0"));
    daemon.request("initialize", &params(&request)?)?;
    let cwd = crate::v1::work(daemon);
    let (first, answer) = made(daemon, &cwd)?;
    ensure(models(&answer).contains(&"other".to_owned()), || {
        format!("other is not offered: {answer}")
    })?;
    let moved = pick(daemon, &first, "other", "other/fast")?;
    ensure(models(&moved).contains(&"other/smart".to_owned()), || {
        format!("other's models: {moved}")
    })?;
    prompt(daemon, &first)?;
    let (second, answer) = made(daemon, &cwd)?;
    ensure(models(&answer).contains(&"other/smart".to_owned()), || {
        format!("other's models are offered: {answer}")
    })?;
    pick(daemon, &second, "other/smart", "other/smart")?;
    prompt(daemon, &second)?;
    let set = acp_v1::SetSessionConfigOptionRequest::new(second, "model", "fake/fast");
    let refused = daemon.request("session/set_config_option", &params(&set)?)?;
    ensure(refused["error"]["code"] == -32602, || {
        format!("a value of another harness after a turn: {refused}")
    })
}

/// What of this case's trace is noise and what is a random id; `None` for another case.
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    // The v1 cases' noise and ids: the same client, the same paths.
    (case == CASE)
        .then(|| crate::v1::shape("v1_client_through_v2_harness"))
        .flatten()
}
