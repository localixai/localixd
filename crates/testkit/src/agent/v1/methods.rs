//! The v1 fake's methods, each request parsed into the SDK's `v1` type and answered with one, as
//! ACP v1 has them: `initialize` (v1 initialization), `authenticate` and `logout`, `session/new`,
//! `session/load` (the history replayed as updates before the answer) and `session/resume`
//! (none) (v1 session setup), `session/prompt` answered `{stopReason}` when its turn ends (v1
//! prompt turn), `session/set_mode` (v1 session modes), `session/set_config_option` (v1 session
//! config options), `session/list` (v1 session list), `session/close` and `session/delete`.

use super::super::abort::Abort;
use super::super::error::RpcError;
use super::super::handlers::{accepted, close, delete, is_absolute, list, session_of};
use super::super::options::{fake_options, set_option};
use super::super::rpc::Reply;
use super::super::store::FakeSession;
use super::super::{Agent, Quirk};
use super::{parsed, typed};
use agent_client_protocol_schema::{ProtocolVersion, v1};
use serde_json::{Value, json};
use std::rc::Rc;

/// Answers one request of a v1 client.
pub(in super::super) async fn request(
    agent: Rc<Agent>,
    method: String,
    params: Value,
    cancel: Abort,
) -> Result<Reply, RpcError> {
    let answer = match method.as_str() {
        "initialize" => initialize(&agent, &params),
        "authenticate" => {
            let asked = parsed::<v1::AuthenticateRequest>(&params)?;
            if asked.method_id.to_string() != "login" {
                return Err(RpcError::invalid_params(params));
            }
            agent.signed_in.set(true);
            typed(&v1::AuthenticateResponse::new())
        }
        "logout" if agent.options.has(Quirk::RequireAuth) => {
            parsed::<v1::LogoutRequest>(&params)?;
            agent.signed_in.set(false);
            typed(&v1::LogoutResponse::new())
        }
        "session/new" => new(&agent, &params, &cancel).await,
        "session/load" => opened(&agent, &params, true).await,
        "session/resume" => opened(&agent, &params, false).await,
        "session/prompt" => return prompt(&agent, &params).await,
        "session/set_mode" => {
            let asked = parsed::<v1::SetSessionModeRequest>(&params)?;
            let value = json!({ "configId": "mode", "type": "id", "value": asked.mode_id });
            set(&agent, &params, &value).await?;
            typed(&v1::SetSessionModeResponse::new())
        }
        "session/set_config_option" => set_config_option(&agent, &params).await,
        "session/list" => {
            parsed::<v1::ListSessionsRequest>(&params)?;
            typed(&parsed::<v1::ListSessionsResponse>(&list(&agent, &params))?)
        }
        "session/close" => {
            parsed::<v1::CloseSessionRequest>(&params)?;
            close(&agent, &params).await;
            typed(&v1::CloseSessionResponse::new())
        }
        "session/delete" => {
            parsed::<v1::DeleteSessionRequest>(&params)?;
            delete(&agent, &params).await?;
            typed(&v1::DeleteSessionResponse::new())
        }
        _ => Err(RpcError::method_not_found(&method)),
    };
    answer.map(Reply::from)
}

/// `protocolVersion: 1` whatever was asked: a v1 agent answers the latest version it supports to
/// a version it does not (v1 initialization, "Version negotiation").
fn initialize(agent: &Agent, params: &Value) -> Result<Value, RpcError> {
    let asked = parsed::<v1::InitializeRequest>(params)?;
    *agent.v1.client.borrow_mut() = asked.client_capabilities;
    let (methods, auth) = if agent.options.has(Quirk::RequireAuth) {
        let login = v1::AuthMethod::Agent(v1::AuthMethodAgent::new("login", "Log in"));
        let auth = v1::AgentAuthCapabilities::new().logout(v1::LogoutCapabilities::new());
        (vec![login], auth)
    } else {
        (Vec::new(), v1::AgentAuthCapabilities::new())
    };
    let sessions = v1::SessionCapabilities::new()
        .list(v1::SessionListCapabilities::new())
        .resume(v1::SessionResumeCapabilities::new())
        .close(v1::SessionCloseCapabilities::new())
        .delete(v1::SessionDeleteCapabilities::new());
    let prompt = v1::PromptCapabilities::new()
        .image(true)
        .embedded_context(true);
    let capabilities = v1::AgentCapabilities::new()
        .load_session(true)
        .prompt_capabilities(prompt)
        .mcp_capabilities(v1::McpCapabilities::new().http(true))
        .session_capabilities(sessions)
        .auth(auth);
    let info = v1::Implementation::new(agent.options.name.clone(), "1.0.0");
    typed(
        &v1::InitializeResponse::new(ProtocolVersion::V1)
            .agent_capabilities(capabilities)
            .auth_methods(methods)
            .agent_info(info),
    )
}

async fn new(agent: &Agent, params: &Value, cancel: &Abort) -> Result<Value, RpcError> {
    if agent.options.has(Quirk::HangOnNew) {
        cancel.wait().await;
        return Err(RpcError::cancelled());
    }
    let asked = parsed::<v1::NewSessionRequest>(params)?;
    mcp_servers(params)?;
    if !agent.signed_in.get() {
        return Err(RpcError::auth_required());
    }
    let session = agent
        .store
        .borrow_mut()
        .create(&asked.cwd.display().to_string());
    agent.persist().await?;
    let session = session.borrow();
    let (options, modes) = picker(agent, &session)?;
    let answer = v1::NewSessionResponse::new(session.id.clone())
        .modes(modes)
        .config_options(options);
    typed(&answer)
}

/// `session/load` (`replay`: the history said as updates before the answer) or `session/resume`
/// (none), both answered with the session's modes and options (v1 session setup).
async fn opened(agent: &Agent, params: &Value, replay: bool) -> Result<Value, RpcError> {
    if replay {
        parsed::<v1::LoadSessionRequest>(params)?;
    } else {
        parsed::<v1::ResumeSessionRequest>(params)?;
    }
    let session = session_of(agent, params)?;
    mcp_servers(params)?;
    if replay {
        agent.replay(&session).await?;
    }
    let session = session.borrow();
    let (options, modes) = picker(agent, &session)?;
    if replay {
        typed(
            &v1::LoadSessionResponse::new()
                .modes(modes)
                .config_options(options),
        )
    } else {
        typed(
            &v1::ResumeSessionResponse::new()
                .modes(modes)
                .config_options(options),
        )
    }
}

/// A prompt inserted and its turn run; the answer is its end: `end_turn`, `cancelled`, or the
/// turn's failure as the error answer (v1 prompt turn, "Completion").
async fn prompt(agent: &Rc<Agent>, params: &Value) -> Result<Reply, RpcError> {
    parsed::<v1::PromptRequest>(params)?;
    let session = session_of(agent, params)?;
    let prompt = accepted(params)?;
    let (_, start, ended) = agent.insert(&session, &prompt).await?;
    tokio::task::spawn_local(start);
    let idle = ended.await.map_err(|_gone| RpcError::closed())?;
    let reason = match idle["stopReason"].as_str() {
        Some("cancelled") => v1::StopReason::Cancelled,
        Some("error") => {
            let error = &idle["error"];
            let code = error["code"].as_i64().unwrap_or(-32603);
            let message = error["message"].as_str().unwrap_or_default();
            return Err(RpcError::new(code, message, error.get("data").cloned()));
        }
        _ => v1::StopReason::EndTurn,
    };
    typed(&v1::PromptResponse::new(reason)).map(Reply::from)
}

/// v1's `session/set_config_option`: a select's value bare, a boolean's with `type: "boolean"`
/// (v1 session config options, "Setting a config option"); answered with every option.
async fn set_config_option(agent: &Agent, params: &Value) -> Result<Value, RpcError> {
    let asked = parsed::<v1::SetSessionConfigOptionRequest>(params)?;
    // A value is a select's id or a boolean; v1 has no other (v1 schema
    // `SessionConfigOptionValue`), and the SDK's enum is open only for later versions.
    let mut value = if let v1::SessionConfigOptionValue::Boolean { value } = &asked.value {
        json!({ "type": "boolean", "value": value })
    } else {
        json!({ "type": "id", "value": asked.value.as_value_id() })
    };
    value["configId"] = json!(asked.config_id);
    let session = set(agent, params, &value).await?;
    let (options, _) = picker(agent, &session.borrow())?;
    typed(&v1::SetSessionConfigOptionResponse::new(options))
}

/// Sets an option of the session `params` names, by the store's own rule (`set_option`).
async fn set(
    agent: &Agent,
    params: &Value,
    value: &Value,
) -> Result<super::super::store::Shared, RpcError> {
    let session = session_of(agent, params)?;
    set_option(&mut session.borrow_mut(), value)?;
    agent.persist().await?;
    Ok(session)
}

/// The session's options as v1 says them, and its modes kept in step with the mode option (v1
/// session config options, "Relationship to session modes": an agent sends both). A boolean
/// option only to a client that takes one ("Boolean config options").
fn picker(
    agent: &Agent,
    session: &FakeSession,
) -> Result<(Vec<v1::SessionConfigOption>, v1::SessionModeState), RpcError> {
    let booleans = agent.v1.booleans();
    let mut options = Vec::new();
    for option in fake_options(session).as_array().into_iter().flatten() {
        if option["type"] == "boolean" && !booleans {
            continue;
        }
        let mut option = option.clone();
        if let Some(fields) = option.as_object_mut()
            && let Some(id) = fields.remove("configId")
        {
            fields.insert("id".into(), id);
        }
        options.push(parsed::<v1::SessionConfigOption>(&option)?);
    }
    let mut modes = Vec::new();
    for option in &options {
        if let v1::SessionConfigKind::Select(select) = &option.kind
            && option.category == Some(v1::SessionConfigOptionCategory::Mode)
            && let v1::SessionConfigSelectOptions::Ungrouped(values) = &select.options
        {
            let each = values
                .iter()
                .map(|one| v1::SessionMode::new(one.value.to_string(), one.name.clone()));
            modes.extend(each);
        }
    }
    Ok((
        options,
        v1::SessionModeState::new(session.mode.clone(), modes),
    ))
}

/// The MCP servers the fake takes, from v1's list: stdio (no `type` in v1) by an absolute
/// command, and `http`; `sse` is not advertised (v1 initialization, "MCP capabilities").
fn mcp_servers(params: &Value) -> Result<(), RpcError> {
    for server in params["mcpServers"].as_array().into_iter().flatten() {
        match server["type"].as_str() {
            Some("http") => {}
            None if server["command"].as_str().is_some_and(is_absolute) => {}
            None => {
                let data = json!({ "name": server["name"], "command": server["command"] });
                let why = "MCP server command must be an absolute path";
                return Err(RpcError::invalid_params_because(data, why));
            }
            Some(other) => {
                let why = format!("Unsupported MCP server transport {other}");
                return Err(RpcError::invalid_params_because(
                    json!({ "type": other }),
                    &why,
                ));
            }
        }
    }
    Ok(())
}
