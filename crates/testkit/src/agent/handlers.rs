//! The fake agent's methods, each as the TypeScript fake answers it (`fake-agent.ts`); a v1 agent
//! ([`Quirk::V1`]) has its own lane (`v1`), which takes what it shares from here.

use super::abort::Abort;
use super::error::RpcError;
use super::options::{apply_initial, fake_capabilities, fake_options, session_options, set_option};
use super::rpc::{Reply, version_refused};
use super::store::{FakeStore, Shared};
use super::{Agent, Quirk};
use serde_json::{Value, json};
use std::rc::Rc;

/// Content a prompt may carry: the baseline `text` and `resource_link`, and what is advertised.
const ACCEPTED: [&str; 4] = ["text", "resource_link", "image", "resource"];

/// The MCP transports the SDK knows; the fake says `stdio` and `http`.
const TRANSPORTS: [&str; 3] = ["stdio", "http", "sse"];

/// One request to answer: its method, params, cancel and id.
pub(super) struct Request {
    pub(super) method: String,
    pub(super) params: Value,
    pub(super) cancel: Abort,
    pub(super) id: Value,
}

/// Answers one request.
pub(super) async fn request(agent: Rc<Agent>, call: Request) -> Result<Reply, RpcError> {
    let Request {
        method,
        params,
        cancel,
        id,
    } = call;
    if agent.options.has(Quirk::V1) {
        return super::v1::request(agent, method, params, cancel).await;
    }
    match method.as_str() {
        "initialize" => match version_refused(&params) {
            Some(refused) => Err(refused),
            None => Ok(initialize(&agent, &params).into()),
        },
        "auth/login" => super::sign_in::login(&agent, &params, &cancel, id)
            .await
            .map(Reply::from),
        "auth/logout" => {
            agent.signed_in.set(!agent.options.has(Quirk::RequireAuth));
            Ok(json!({}).into())
        }
        "session/new" => new(&agent, &params, &cancel).await.map(Reply::from),
        "session/options" => {
            let answer = session_options(agent.options.has(Quirk::SessionOptions), &params["cwd"])?;
            agent.store.borrow_mut().asked_options();
            Ok(answer.into())
        }
        "session/resume" => resume(&agent, &params).await.map(Reply::from),
        "session/list" => Ok(list(&agent, &params).into()),
        "session/close" => {
            close(&agent, &params).await;
            Ok(json!({}).into())
        }
        "session/delete" => delete(&agent, &params).await.map(Reply::from),
        "session/set_config_option" => {
            let session = session_of(&agent, &params)?;
            set_option(&mut session.borrow_mut(), &params)?;
            agent.persist().await?;
            let options = fake_options(&session.borrow());
            Ok(json!({ "configOptions": options }).into())
        }
        "session/prompt" => prompt(&agent, &params).await,
        // A call or a terminal of one of its sessions is stopped; nothing of the fake runs past
        // its turn, so any id of a session it has is taken (ACP v2: an empty result once the
        // cancel is accepted), one of a session it does not have is `-32602`.
        "tool_call/cancel" | "terminal/cancel" => session_of(&agent, &params)
            .map(|_| json!({}).into())
            .map_err(|_unknown| RpcError::invalid_params(params)),
        _ => Err(RpcError::method_not_found(&method)),
    }
}

/// Hears one notification: `session/cancel` alone means something to the fake.
pub(super) fn notified(agent: &Agent, method: &str, params: &Value) {
    if method != "session/cancel" {
        return;
    }
    let id = params["sessionId"].as_str().unwrap_or_default();
    let lane = agent.lanes.borrow().get(id).cloned();
    if let Some(lane) = lane {
        lane.borrow_mut().cancel();
    }
}

fn initialize(agent: &Agent, params: &Value) -> Value {
    let methods = super::sign_in::methods(agent, params);
    json!({
        "protocolVersion": 2,
        "info": { "name": agent.options.name, "version": "1.0.0" },
        "capabilities": fake_capabilities(agent.options.has(Quirk::SessionOptions)),
        "authMethods": methods,
    })
}

/// The session a request names, or `-32002`.
pub(super) fn session_of(agent: &Agent, params: &Value) -> Result<Shared, RpcError> {
    let id = &params["sessionId"];
    agent
        .store
        .borrow()
        .get(id.as_str().unwrap_or_default())
        .ok_or_else(|| RpcError::session_not_found(id))
}

async fn new(agent: &Agent, params: &Value, cancel: &Abort) -> Result<Value, RpcError> {
    if agent.options.has(Quirk::HangOnNew) {
        cancel.wait().await;
        return Err(RpcError::cancelled());
    }
    supported_mcp_servers(&params["mcpServers"])?;
    if !agent.signed_in.get() {
        return Err(RpcError::auth_required());
    }
    let cwd = params["cwd"].as_str().unwrap_or_default();
    let session = agent.store.borrow_mut().create(cwd);
    let enabled = agent.options.has(Quirk::SessionOptions);
    apply_initial(&mut session.borrow_mut(), &params["configOptions"], enabled);
    agent.persist().await?;
    let session = session.borrow();
    Ok(json!({ "sessionId": session.id, "configOptions": fake_options(&session) }))
}

async fn resume(agent: &Agent, params: &Value) -> Result<Value, RpcError> {
    let session = session_of(agent, params)?;
    supported_mcp_servers(&params["mcpServers"])?;
    let from = &params["replayFrom"];
    if !from.is_null() {
        if from["type"] != "start" {
            return Err(RpcError::invalid_params(json!({ "replayFrom": from })));
        }
        if agent.options.has(Quirk::StallReplay) {
            agent.released.wait().await;
        }
        agent.replay(&session).await?;
    }
    // The current state after any replay, as v2 asks of every resume.
    let id = session.borrow().id.clone();
    let lane = agent.lanes.borrow().get(&id).cloned();
    let busy = lane.is_some_and(|lane| lane.borrow().current.is_some());
    let state = if busy { "running" } else { "idle" };
    agent
        .update(
            &id,
            json!({ "sessionUpdate": "state_update", "state": state }),
        )
        .await?;
    Ok(json!({ "configOptions": fake_options(&session.borrow()) }))
}

/// Newest first, two to a page, `cwd` kept exactly; the cursor is where the page starts.
pub(super) fn list(agent: &Agent, params: &Value) -> Value {
    let cwd = params["cwd"].as_str().filter(|cwd| !cwd.is_empty());
    let store = agent.store.borrow();
    let mut all: Vec<_> = store
        .sessions()
        .iter()
        .map(|one| one.borrow())
        .filter(|one| cwd.is_none_or(|cwd| one.cwd == cwd))
        .collect();
    all.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    let start = params["cursor"]
        .as_str()
        .and_then(|cursor| cursor.parse::<usize>().ok())
        .unwrap_or(0);
    let page: Vec<Value> = all
        .iter()
        .skip(start)
        .take(2)
        .map(|one| FakeStore::info(one))
        .collect();
    let next = (start + 2 < all.len()).then(|| (start + 2).to_string());
    json!({ "sessions": page, "nextCursor": next })
}

/// Deleting forgets the session and stops its turn.
pub(super) async fn delete(agent: &Agent, params: &Value) -> Result<Value, RpcError> {
    let id = params["sessionId"].as_str().unwrap_or_default();
    if let Some(lane) = agent.lanes.borrow_mut().remove(id) {
        lane.borrow_mut().cancel();
    }
    agent.store.borrow_mut().delete(id);
    agent.persist().await?;
    Ok(json!({}))
}

/// Closing cancels as `session/cancel` would, and answers once the turn reported idle.
pub(super) async fn close(agent: &Agent, params: &Value) {
    let id = params["sessionId"].as_str().unwrap_or_default();
    let lane = agent.lanes.borrow().get(id).cloned();
    let Some(lane) = lane else {
        return;
    };
    let running = lane.borrow().current.clone();
    lane.borrow_mut().cancel();
    if let Some(running) = running {
        running.done.wait().await;
    }
}

async fn prompt(agent: &Rc<Agent>, params: &Value) -> Result<Reply, RpcError> {
    let session = session_of(agent, params)?;
    let prompt = accepted(params)?;
    let lane = agent.lane(&session.borrow().id);
    let key = params["idempotencyKey"].as_str().map(ToOwned::to_owned);
    if let Some(key) = &key {
        let known = lane.borrow().keys.get(key).cloned();
        if let Some(known) = known {
            return Ok(json!({ "messageId": known.get().await? }).into());
        }
    }
    let known = super::lane::Known::default();
    if let Some(key) = &key {
        lane.borrow_mut().keys.insert(key.clone(), known.clone());
    }
    match agent.insert(&session, &prompt).await {
        Ok((message_id, start, _ended)) => {
            known.set(Ok(message_id.clone()));
            Ok(Reply {
                result: json!({ "messageId": message_id }),
                then: Some(start),
            })
        }
        Err(error) => {
            if let Some(key) = &key {
                lane.borrow_mut().keys.remove(key);
            }
            known.set(Err(error.clone()));
            Err(error)
        }
    }
}

/// A prompt's content blocks, or `-32602` naming the first of a type the fake does not take.
pub(super) fn accepted(params: &Value) -> Result<Vec<Value>, RpcError> {
    let prompt = params["prompt"].as_array().cloned().unwrap_or_default();
    let refused = prompt
        .iter()
        .find(|block| !ACCEPTED.contains(&block["type"].as_str().unwrap_or_default()));
    if let Some(refused) = refused {
        let data = refused
            .get("type")
            .map_or_else(|| json!({}), |kind| json!({ "type": kind }));
        return Err(RpcError::invalid_params(data));
    }
    Ok(prompt)
}

/// The SDK's `assertSupportedMcpServers` for the fake's `stdio` and `http`.
fn supported_mcp_servers(servers: &Value) -> Result<(), RpcError> {
    let mut names = Vec::new();
    for server in servers.as_array().into_iter().flatten() {
        let (name, kind) = (&server["name"], &server["type"]);
        if let Some(text) = name.as_str() {
            if names.contains(&text) {
                let why = format!("Duplicate MCP server name {text}");
                return Err(RpcError::invalid_params_because(
                    json!({ "name": name }),
                    &why,
                ));
            }
            names.push(text);
        }
        let kind_text = kind.as_str().unwrap_or("undefined");
        if !TRANSPORTS.contains(&kind_text) || !["stdio", "http"].contains(&kind_text) {
            let data = if kind.is_null() {
                json!({})
            } else {
                json!({ "type": kind })
            };
            let why = format!("Unsupported MCP server transport {kind_text}");
            return Err(RpcError::invalid_params_because(data, &why));
        }
        let command = &server["command"];
        let absolute = command.as_str().is_some_and(is_absolute);
        if kind_text == "stdio" && !absolute {
            // JavaScript's `String(command)`: a missing one is `undefined`.
            let shown = match command {
                Value::String(text) => text.clone(),
                Value::Null => "undefined".to_owned(),
                other
                @ (Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_)) => {
                    other.to_string()
                }
            };
            let why = format!("MCP server command must be an absolute path: {shown}");
            let data = json!({ "name": name, "command": command });
            return Err(RpcError::invalid_params_because(data, &why));
        }
    }
    Ok(())
}

/// Whether `path` is absolute in POSIX or Windows syntax, as the SDK decides it.
pub(super) fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    path.starts_with('/') || path.starts_with('\\') || drive
}
