//! The cases of ACP v1 (site/content/docs/versions.md): a v1 client served in v1 through the daemon's
//! translator, and a harness that answers v1 driven through it. Every message to and from a v1
//! client is held to `v1.schema.json` (the [`Daemon`]'s version, chosen by the case's
//! `initialize`), every message to a v2 client to v2's. A v1 client's requests are the SDK's
//! typed `v1` values ([`acp_v1`]). The harness's side of the v1 harness case is the fake agent's
//! v1 lane (`FAKE_AGENT_ACP=1`), which parses every frame it is sent into its v1 type and refuses
//! one that is not.

use localixd_conformance::{Daemon, Failure, Home, Outcome, Version, acp_v1, ensure};
use localixd_contracts::ProtocolVersion;
use serde_json::{Value, json};

/// The client the suite says it is.
fn info() -> acp_v1::Implementation {
    acp_v1::Implementation::new("localixd-conformance", "0")
}

/// The v1 client's `initialize`, advertising the extension in `clientCapabilities._meta` (the
/// translator carries it to v2's `capabilities._meta`), so it is told of the list and the rest.
fn hello() -> acp_v1::InitializeRequest {
    let caps = acp_v1::ClientCapabilities::new().meta(localixd_contracts::meta::advertisement());
    acp_v1::InitializeRequest::new(ProtocolVersion::V1)
        .client_capabilities(caps)
        .client_info(info())
}

/// A typed request as its params.
fn params(request: &impl serde::Serialize) -> Result<Value, Failure> {
    serde_json::to_value(request).map_err(|error| Failure(error.to_string()))
}

/// The case whose harness is the fake agent in its v1 lane: its entry of `harnesses.toml` sets
/// `FAKE_AGENT_ACP=1` (the entry ends the file, so the line is its).
pub(crate) fn prepare(case: &str, home: &Home) -> Result<(), Failure> {
    if case != "v2_client_through_v1_harness" {
        return Ok(());
    }
    let config = home.path().join("harnesses.toml");
    let failed = |error: std::io::Error| Failure(format!("harnesses.toml: {error}"));
    let mut harnesses = std::fs::read_to_string(&config).map_err(failed)?;
    harnesses.push_str("env = { FAKE_AGENT_ACP = \"1\" }\n");
    std::fs::write(&config, harnesses).map_err(failed)
}

/// `initialize` of a v1 client: answered in v1 (`protocolVersion: 1`, `agentCapabilities`,
/// `agentInfo`), on a connection whose every message is v1's; the extension is advertised in
/// `agentCapabilities._meta`, where v1 puts it.
pub(crate) fn initialize_v1(daemon: &mut Daemon) -> Outcome {
    let answer = daemon.request("initialize", &params(&hello())?)?;
    ensure(daemon.version() == Version::V1, || {
        "not a v1 connection".into()
    })?;
    let result = &answer["result"];
    ensure(result["protocolVersion"] == 1, || {
        format!("not v1: {answer}")
    })?;
    ensure(result["agentCapabilities"]["loadSession"] == true, || {
        format!("agentCapabilities: {answer}")
    })?;
    let advertised = &result["agentCapabilities"]["_meta"][localixd_contracts::meta::PROTOCOL];
    ensure(
        *advertised == localixd_contracts::meta::LOCALIX_PROTOCOL,
        || format!("agentCapabilities._meta: {answer}"),
    )?;
    ensure(result["agentInfo"]["name"].is_string(), || {
        format!("agentInfo: {answer}")
    })
}

/// `initialize` asking version 0: `-32022` naming both versions served (ACP v2 initialization,
/// "Version negotiation"; D3).
pub(crate) fn initialize_version_zero_refused(daemon: &mut Daemon) -> Outcome {
    let request = acp_v1::InitializeRequest::new(ProtocolVersion::V0).client_info(info());
    let answer = daemon.request("initialize", &params(&request)?)?;
    let error = &answer["error"];
    ensure(error["code"] == -32022, || format!("not -32022: {answer}"))?;
    ensure(error["data"]["supported"] == json!([1, 2]), || {
        format!("supported: {answer}")
    })
}

/// A v1 client through the fake v2 agent: the list settled, a session made (v1 options and modes),
/// a prompt answered `{stopReason}` at its turn's end with the v1 updates before it, the mode and
/// the model set in v1's forms, the session loaded (its history as updates before the answer)
/// and listed.
pub(crate) fn v1_client_through_v2_harness(daemon: &mut Daemon) -> Outcome {
    daemon.request("initialize", &params(&hello())?)?;
    daemon.request(
        "session/list",
        &params(&acp_v1::ListSessionsRequest::new())?,
    )?;
    daemon.notified("_ai.localix/sessions/pending")?;
    let cwd = work(daemon);
    let made = daemon.request(
        "session/new",
        &params(&acp_v1::NewSessionRequest::new(&cwd))?,
    )?;
    let session = made["result"]["sessionId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let model = option(&made["result"]["configOptions"], "id", "model");
    let value = values(model).get(1).copied().unwrap_or_default().to_owned();
    ensure(!session.is_empty() && !value.is_empty(), || {
        format!("session/new: {made}")
    })?;
    let prompt = acp_v1::PromptRequest::new(session.clone(), vec!["say hi".into()]);
    let answer = daemon.request("session/prompt", &params(&prompt)?)?;
    ensure(
        answer["result"] == json!({ "stopReason": "end_turn" }),
        || format!("session/prompt: {answer}"),
    )?;
    let set_mode = acp_v1::SetSessionModeRequest::new(session.clone(), "code");
    daemon.request("session/set_mode", &params(&set_mode)?)?;
    let set = acp_v1::SetSessionConfigOptionRequest::new(session.clone(), "model", value.as_str());
    let answer = daemon.request("session/set_config_option", &params(&set)?)?;
    let options = &answer["result"]["configOptions"];
    ensure(
        option(options, "id", "model")["currentValue"] == value.as_str(),
        || format!("session/set_config_option: {answer}"),
    )?;
    let load = acp_v1::LoadSessionRequest::new(session.clone(), &cwd);
    daemon.request("session/load", &params(&load)?)?;
    let listed = daemon.request(
        "session/list",
        &params(&acp_v1::ListSessionsRequest::new())?,
    )?;
    ensure(
        listed["result"]["sessions"][0]["sessionId"] == session.as_str(),
        || format!("session/list: {listed}"),
    )
}

/// A v2 client through the fake agent in its v1 lane: a session whose picker comes from the
/// harness's v1 modes and options, a prompt answered `{messageId}` with its turn told by
/// `state_update` running then idle, a permission put in v2's shape and answered, and a resume
/// whose replay ends in `replay_complete`.
pub(crate) fn v2_client_through_v1_harness(daemon: &mut Daemon) -> Outcome {
    let init = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "localixd-conformance", "version": "0" } });
    daemon.request("initialize", &init)?;
    let cwd = work(daemon);
    let made = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    let session = made["result"]["sessionId"].clone();
    let options = &made["result"]["configOptions"];
    ensure(option(options, "category", "mode").is_object(), || {
        format!("no mode option: {made}")
    })?;
    let prompt = json!({ "sessionId": session, "prompt": [{ "type": "text", "text": "permit" }] });
    let answer = daemon.request("session/prompt", &prompt)?;
    ensure(answer["result"]["messageId"].is_string(), || {
        format!("session/prompt: {answer}")
    })?;
    let asked = daemon.asked("session/request_permission")?;
    ensure(asked["params"]["subject"]["type"] == "tool_call", || {
        format!("permission: {asked}")
    })?;
    let allow = json!({ "outcome": { "outcome": "selected", "optionId": "allow" } });
    daemon.answer(&asked["id"], "session/request_permission", &allow)?;
    until_idle(daemon)?;
    let resume = json!({ "sessionId": session, "cwd": cwd, "mcpServers": [], "replayFrom": { "type": "start" } });
    let resumed = daemon.request("session/resume", &resume)?;
    ensure(resumed.get("result").is_some(), || {
        format!("session/resume: {resumed}")
    })
}

/// Waits for the turn under way to end: the session's `state_update` idle.
fn until_idle(daemon: &mut Daemon) -> Outcome {
    loop {
        let note = daemon.notified("session/update")?;
        let update = &note["update"];
        if update["sessionUpdate"] == "state_update" && update["state"] == "idle" {
            return Ok(());
        }
    }
}

/// The first option of `options` whose `key` is `value`, or null.
fn option<'a>(options: &'a Value, key: &str, value: &str) -> &'a Value {
    let all = options.as_array().map_or(&[][..], Vec::as_slice);
    all.iter()
        .find(|one| one[key] == value)
        .unwrap_or(&Value::Null)
}

/// Every value a select option offers, its groups flattened (the daemon groups a model's values
/// by harness).
fn values(option: &Value) -> Vec<&str> {
    let items = option["options"].as_array().map_or(&[][..], Vec::as_slice);
    items
        .iter()
        .flat_map(|item| match item["options"].as_array() {
            Some(inner) => inner.iter().collect(),
            None => vec![item],
        })
        .filter_map(|one| one["value"].as_str())
        .collect()
}

/// The work folder as the system names it (the daemon keeps a session's folder so).
pub(crate) fn work(daemon: &Daemon) -> String {
    let work = daemon.home().work();
    std::fs::canonicalize(work)
        .unwrap_or_else(|_| work.to_path_buf())
        .display()
        .to_string()
}

/// What of these cases' traces is noise (moments, a cursor's random epoch) and what is a random
/// id or a temporary folder; `None` for a case not of this file.
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match case {
        "v1_client_through_v2_harness" | "v2_client_through_v1_harness" => Some((NOISE, IDS)),
        _ => None,
    }
}

/// The sessions' moments, when their turns began, and the moment of each update of a session's
/// stream.
const NOISE: &[&str] = &[
    "/params/_meta/ai.localix~1at",
    "/params/session/_meta/ai.localix~1turn/since",
    "/result/sessions/0/_meta/ai.localix~1turn/since",
    "/params/session/updatedAt",
    "/params/update/updatedAt",
    "/result/sessions/0/updatedAt",
];

/// The list's cursors, a session's stream's cursor (a random epoch per daemon), the key the
/// daemon gives a prompt, the id of a question it puts (a string; the case's own ids are
/// numbers), and where a session's id and folder are.
const IDS: &[&str] = &[
    "/params/_meta/ai.localix~1cursor",
    "/params/update/_meta/ai.localix~1prompt/idempotencyKey",
    "/id",
    "/params/cursor",
    "/result/_meta/ai.localix~1list/cursor",
    "/params/cwd",
    "/params/sessionId",
    "/params/session/cwd",
    "/params/session/sessionId",
    "/result/sessionId",
];
