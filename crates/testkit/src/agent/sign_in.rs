//! How the fake agent signs in, when it needs a sign-in ([`Quirk::RequireAuth`]): `login`, done
//! when asked; `link`, which asks its client a link to open and then a form for the code it
//! shows, both tied to the `auth/login` request (ACP v2 request-scoped elicitation), as an agent
//! with no browser of its own signs a person in; and, to a client that said `auth.terminal`, a
//! terminal method the client runs itself (ACP `AuthMethodTerminal`, never passed to
//! `auth/login`).

use serde_json::{Value, json};

use super::abort::Abort;
use super::error::RpcError;
use super::{Agent, Quirk};

/// The code the `link` sign-in's form takes.
const CODE: &str = "123456";

/// The methods the agent lists in its `initialize` answer to a client of `params`.
pub(super) fn methods(agent: &Agent, params: &Value) -> Value {
    if !agent.options.has(Quirk::RequireAuth) {
        return json!([]);
    }
    let mut methods = vec![
        json!({ "type": "agent", "methodId": "login", "name": "Log in" }),
        json!({ "type": "agent", "methodId": "link", "name": "Log in with a link" }),
    ];
    if params["capabilities"]["auth"]["terminal"].is_object() {
        methods.push(json!({
            "type": "terminal",
            "methodId": "terminal",
            "name": "Log in in a terminal",
            "args": ["--login"],
            "env": [{ "name": "FAKE_LOGIN", "value": "1" }],
        }));
    }
    Value::Array(methods)
}

/// `auth/login`, the request `id`: `login` at once, `link` through its client's link and form.
pub(super) async fn login(
    agent: &Agent,
    params: &Value,
    cancel: &Abort,
    id: Value,
) -> Result<Value, RpcError> {
    match params["methodId"].as_str() {
        Some("login") => {}
        Some("link") => linked(agent, cancel, id).await?,
        _ => return Err(RpcError::invalid_params(params.clone())),
    }
    agent.signed_in.set(true);
    Ok(json!({}))
}

/// The `link` sign-in: the link opened, its completion said, the code typed.
async fn linked(agent: &Agent, cancel: &Abort, id: Value) -> Result<(), RpcError> {
    let link = json!({
        "requestId": id,
        "mode": "url",
        "elicitationId": "sign-in",
        "url": "https://example.com/device",
        "message": "Open the link to sign in",
    });
    let opened = agent
        .peer
        .request("elicitation/create", link, cancel)
        .await?;
    if opened["action"] != "accept" {
        return Err(RpcError::auth_required());
    }
    let complete = json!({ "elicitationId": "sign-in" });
    agent.peer.notify("elicitation/complete", complete).await?;
    let form = json!({
        "requestId": id,
        "mode": "form",
        "message": "The code the page shows",
        "requestedSchema": {
            "type": "object",
            "properties": { "code": { "type": "string", "title": "Code" } },
            "required": ["code"],
        },
    });
    let typed = agent
        .peer
        .request("elicitation/create", form, cancel)
        .await?;
    if typed["action"] == "accept" && typed["content"]["code"] == CODE {
        Ok(())
    } else {
        Err(RpcError::auth_required())
    }
}
