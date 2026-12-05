//! `initialize` between the versions (ACP v2 migration, "Initialization" and "Authentication"):
//! v1's role-named `clientInfo`/`agentInfo` and `clientCapabilities`/`agentCapabilities` become
//! v2's `info` (required) and `capabilities`, boolean markers become objects, and auth method
//! descriptors rename `id` to `methodId`, carry a `type`, and list a terminal method's `env` as
//! `{name, value}` entries.

use crate::caps::{ClientCaps, HarnessCaps};
use crate::json::{self, Object, mark, marker};
use crate::step::{Loss, Reason};
use agent_client_protocol_schema::{ProtocolVersion, v1};
use localixd_contracts::acp::{Error, InitializeRequest};
use serde_json::{Value, json};

/// The versions the daemon speaks, for `-32022`'s `supported`.
const SUPPORTED: [ProtocolVersion; 2] = [ProtocolVersion::V1, ProtocolVersion::V2];

/// A v1 client's `initialize` → the v2 `initialize` the core reads, and what the client
/// advertised. Version 0 is `-32022` with `requested` and `supported` (v2 "Version negotiation",
/// the schema crate's `Error::unsupported_protocol_version`); a missing, non-integer or
/// out-of-range version, or params not of v1's shape, is `-32602` ("Version mismatch is an
/// initialization failure"). `info` defaults to `unknown`/`unknown` when the client sent none, as
/// the Rust SDK's router does (rust-sdk `md/protocol-v2.md`, "Version routing").
pub(crate) fn client_request(params: &Value) -> Result<(Value, ClientCaps), Error> {
    let version = params
        .get("protocolVersion")
        .and_then(Value::as_u64)
        .and_then(|version| u16::try_from(version).ok())
        .ok_or_else(|| json::invalid_params("protocolVersion"))?;
    if version == 0 {
        return Err(Error::unsupported_protocol_version(
            ProtocolVersion::V0,
            &SUPPORTED,
        ));
    }
    if serde_json::from_value::<v1::InitializeRequest>(params.clone()).is_err() {
        return Err(json::invalid_params("initialize"));
    }
    let caps = params
        .get("clientCapabilities")
        .cloned()
        .unwrap_or_default();
    let info = match json::get(params, "clientInfo") {
        Some(info)
            if json::text(info, "name").is_some() && json::text(info, "version").is_some() =>
        {
            info.clone()
        }
        Some(_) | None => json!({ "name": "unknown", "version": "unknown" }),
    };
    // The client capability table: `auth.terminal` true → `{}`, `elicitation` kept; `fs`,
    // `terminal`, `session.*`, `plan` and `subagents` have no v2 marker (kept in `ClientCaps`).
    let mut v2 = Object::new();
    if marker(&caps, &["auth", "terminal"]) {
        v2.insert("auth".into(), json!({ "terminal": {} }));
    }
    json::carry(&caps, &mut v2, "elicitation");
    json::carry(&caps, &mut v2, "_meta");
    let mut request = Object::new();
    request.insert("protocolVersion".into(), 2.into());
    request.insert("info".into(), info);
    request.insert("capabilities".into(), Value::Object(v2));
    json::carry(params, &mut request, "_meta");
    Ok((Value::Object(request), ClientCaps::read(&caps)))
}

/// The daemon's v2 `initialize` for a harness, said so that a v1 harness reads it too: one
/// request goes before the version is known (D3), and a v1 agent reads its client's
/// capabilities under `clientCapabilities`, where v2's `capabilities` means nothing to it. So the
/// client capability table read backwards for what a harness may gate on: `auth.terminal` `{}`
/// → `true`, and a v1 harness lists its terminal sign-in methods as a v2 one does. The v2 schema
/// leaves other properties open, and a v2 harness ignores the key.
pub(crate) fn harness_request(request: &InitializeRequest) -> Result<Value, serde_json::Error> {
    let mut params = serde_json::to_value(request)?;
    let caps = params.get("capabilities").cloned().unwrap_or_default();
    if json::get(&caps, "auth")
        .and_then(|auth| json::get(auth, "terminal"))
        .is_some()
    {
        params["clientCapabilities"] = json!({ "auth": { "terminal": true } });
    }
    Ok(params)
}

/// The core's v2 `initialize` answer → v1's, by the agent capability table read backwards:
/// `loadSession` true (the core resumes with replay), prompt and MCP markers as booleans,
/// `list`/`resume`/`close` (v2 baseline once `session` is advertised), `delete` and
/// `additionalDirectories` from their markers, `auth.logout` when `authMethods` is non-empty.
pub(crate) fn answer_down(result: &Value) -> (Value, Vec<Loss>) {
    let mut lost = Vec::new();
    let caps = result.get("capabilities").cloned().unwrap_or_default();
    let mut agent = Object::new();
    if let Some(session) = json::get(&caps, "session") {
        agent.insert("loadSession".into(), true.into());
        let prompt = session.get("prompt").cloned().unwrap_or_default();
        let mut prompts = Object::new();
        for key in ["image", "audio", "embeddedContext"] {
            prompts.insert(key.into(), marker(&prompt, &[key]).into());
        }
        json::carry(&prompt, &mut prompts, "_meta");
        agent.insert("promptCapabilities".into(), Value::Object(prompts));
        let mcp = session.get("mcp").cloned().unwrap_or_default();
        let mut mcps = Object::new();
        mcps.insert("http".into(), marker(&mcp, &["http"]).into());
        mcps.insert("sse".into(), false.into());
        json::carry(&mcp, &mut mcps, "_meta");
        agent.insert("mcpCapabilities".into(), Value::Object(mcps));
        let mut sessions = Object::new();
        for key in ["list", "resume", "close"] {
            sessions.insert(key.into(), mark());
        }
        for key in ["delete", "additionalDirectories", "systemPrompt"] {
            json::carry(session, &mut sessions, key);
        }
        agent.insert("sessionCapabilities".into(), Value::Object(sessions));
    }
    let methods = result
        .get("authMethods")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !methods.is_empty() {
        agent.insert("auth".into(), json!({ "logout": {} }));
    }
    json::carry(&caps, &mut agent, "_meta");
    let mut answer = Object::new();
    answer.insert("protocolVersion".into(), 1.into());
    answer.insert("agentCapabilities".into(), Value::Object(agent));
    let methods: Vec<Value> = methods
        .iter()
        .filter_map(|m| auth_down(m, &mut lost))
        .collect();
    answer.insert("authMethods".into(), methods.into());
    if let Some(info) = json::get(result, "info") {
        answer.insert("agentInfo".into(), info.clone());
    }
    json::carry(result, &mut answer, "_meta");
    (Value::Object(answer), lost)
}

/// A v1 harness's `initialize` answer → the v2 answer the core reads, and what the harness
/// advertised; `None` when it is not a v1 `InitializeResponse`. MCP stdio is implicit in v1
/// (`protocol_v1_session-setup`, "All Agents MUST support the stdio transport") and explicit in
/// v2; `session` is advertised, the translator answering what the harness lacks of v2's baseline.
pub(crate) fn harness_answer(answer: &Value) -> Result<(Value, HarnessCaps), serde_json::Error> {
    serde_json::from_value::<v1::InitializeResponse>(answer.clone())?;
    let agent = answer.get("agentCapabilities").cloned().unwrap_or_default();
    let prompt = agent.get("promptCapabilities").cloned().unwrap_or_default();
    let mut prompts = Object::new();
    for key in ["image", "audio", "embeddedContext"] {
        if marker(&prompt, &[key]) {
            prompts.insert(key.into(), mark());
        }
    }
    json::carry(&prompt, &mut prompts, "_meta");
    let mcp = agent.get("mcpCapabilities").cloned().unwrap_or_default();
    let mut mcps = Object::new();
    mcps.insert("stdio".into(), mark());
    if marker(&mcp, &["http"]) {
        mcps.insert("http".into(), mark());
    }
    json::carry(&mcp, &mut mcps, "_meta");
    let sessions = agent
        .get("sessionCapabilities")
        .cloned()
        .unwrap_or_default();
    let mut session = Object::new();
    session.insert("prompt".into(), Value::Object(prompts));
    session.insert("mcp".into(), Value::Object(mcps));
    for key in ["delete", "additionalDirectories", "systemPrompt"] {
        json::carry(&sessions, &mut session, key);
    }
    let mut caps = Object::new();
    caps.insert("session".into(), Value::Object(session));
    json::carry(&agent, &mut caps, "_meta");
    let info = json::get(answer, "agentInfo")
        .cloned()
        .unwrap_or_else(|| json!({ "name": "unknown", "version": "unknown" }));
    let methods: Vec<Value> = answer
        .get("authMethods")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |methods| methods.iter().map(auth_up).collect());
    let mut v2 = Object::new();
    v2.insert("protocolVersion".into(), 2.into());
    v2.insert("info".into(), info);
    v2.insert("capabilities".into(), Value::Object(caps));
    v2.insert("authMethods".into(), methods.into());
    json::carry(answer, &mut v2, "_meta");
    Ok((Value::Object(v2), HarnessCaps::read(&agent)))
}

/// A v2 auth method for v1: `agent` is v1's default form (no `type`), `terminal` keeps its type
/// with `env` as an object; another type has no v1 form.
fn auth_down(method: &Value, lost: &mut Vec<Loss>) -> Option<Value> {
    let kind = json::text(method, "type");
    if !matches!(kind, Some("agent" | "terminal")) {
        lost.push(Loss::new("authMethods.type", Reason::UnknownValue));
        return None;
    }
    let mut map = json::object(method.clone());
    json::rename(&mut map, "methodId", "id");
    if kind == Some("agent") {
        map.remove("type");
    } else if let Some(Value::Array(entries)) = map.remove("env") {
        let env: Object = entries
            .iter()
            .filter_map(|entry| {
                Some((
                    json::text(entry, "name")?.to_owned(),
                    entry.get("value")?.clone(),
                ))
            })
            .collect();
        map.insert("env".into(), Value::Object(env));
    }
    json::drop_nulls(&mut map);
    Some(Value::Object(map))
}

/// A v1 auth method for v2: `type` made explicit, `env` as `{name, value}` entries.
fn auth_up(method: &Value) -> Value {
    let mut map = json::object(method.clone());
    json::rename(&mut map, "id", "methodId");
    if json::text(method, "type") == Some("terminal") {
        if let Some(Value::Object(env)) = map.remove("env") {
            let entries: Vec<Value> = env
                .into_iter()
                .map(|(name, value)| json!({ "name": name, "value": value }))
                .collect();
            map.insert("env".into(), entries.into());
        }
    } else {
        map.insert("type".into(), "agent".into());
    }
    json::drop_nulls(&mut map);
    Value::Object(map)
}
