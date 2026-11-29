//! The fake agent's stable ACP v1 lane (`FAKE_AGENT_ACP=1`, [`Quirk::V1`](super::Quirk::V1)): the
//! same store, lanes, scripts and turns as the v2 fake, said in v1's shapes. Its methods are
//! [`methods`]; what a turn says goes through [`V1::said`] ([`updates`]); what it asks a client
//! through [`V1::asked`]. Every message it builds is a typed value of the SDK's `v1` module
//! (`agent-client-protocol-schema` 1.22.0) and every request and answer it reads is parsed into
//! one, so a frame of the wrong version is refused rather than taken; the wire shapes are the
//! vendored `v1.schema.json`'s. What v1 has no word for is not said (a turn's state, the end of
//! a replay, a whole message, a user message during a live turn).

mod methods;
mod updates;

pub(super) use methods::request;

use super::error::RpcError;
use agent_client_protocol_schema::v1;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// A tool call said in a session, by session and tool call id.
type ToolKey = (String, String);

/// What the v1 lane keeps of its one connection.
#[derive(Debug, Default)]
pub(super) struct V1 {
    /// What the client said it can do in `initialize` (ACP v1 initialization, "Client
    /// capabilities"): boolean options, notices and elicitation are said only to one that can
    /// take them.
    client: RefCell<v1::ClientCapabilities>,
    /// Each tool call said, with the content it carries so far: the first update of an id is a
    /// v1 `tool_call`, later ones `tool_call_update`, and v1's `content` replaces the whole list
    /// (ACP v1 prompt turn, "Updating"), so a streamed piece is said with what came before it.
    tools: RefCell<BTreeMap<ToolKey, Vec<v1::ToolCallContent>>>,
}

impl V1 {
    /// A question of the turn's (`session/request_permission`, `elicitation/create`, built in
    /// v2's shape by the scripts) as v1 asks it.
    ///
    /// # Errors
    /// `-32601` for a question this client did not say it takes (elicitation), `-32603` for one
    /// v1 cannot say.
    pub(super) fn asked(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            "session/request_permission" => updates::permission(&params),
            "elicitation/create" => {
                let mode = params["mode"].as_str().unwrap_or_default();
                let client = self.client.borrow();
                let advertised = client.elicitation.as_ref().is_some_and(|can| match mode {
                    "url" => can.url.is_some(),
                    _ => can.form.is_some(),
                });
                if !advertised {
                    return Err(RpcError::method_not_found(method));
                }
                typed(&parsed::<v1::CreateElicitationRequest>(&params)?)
            }
            _ => Ok(params),
        }
    }

    /// Whether the client takes boolean options (ACP v1 session config options, "Boolean config
    /// options").
    fn booleans(&self) -> bool {
        let client = self.client.borrow();
        let options = client
            .session
            .as_ref()
            .and_then(|one| one.config_options.as_ref());
        options.is_some_and(|options| options.boolean.is_some())
    }

    /// Whether the client takes `notice` updates (ACP v1 initialization, "Session notices").
    fn notices(&self) -> bool {
        let client = self.client.borrow();
        client
            .session
            .as_ref()
            .is_some_and(|one| one.notices.is_some())
    }
}

/// A client's answer to a question, parsed as v1 types it.
///
/// # Errors
/// `-32602` for an answer that is not v1's.
pub(super) fn answer(method: &str, answer: Value) -> Result<Value, RpcError> {
    match method {
        "session/request_permission" => typed(&parsed::<v1::RequestPermissionResponse>(&answer)?),
        "elicitation/create" => typed(&parsed::<v1::CreateElicitationResponse>(&answer)?),
        _ => Ok(answer),
    }
}

/// `value` as JSON.
///
/// # Errors
/// `-32603` when a typed value does not become JSON.
fn typed(value: &impl Serialize) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|error| RpcError::other(error.to_string()))
}

/// `value` read as v1's `T`.
///
/// # Errors
/// `-32602` carrying why, for a value that is not one.
fn parsed<T: DeserializeOwned>(value: &Value) -> Result<T, RpcError> {
    serde_json::from_value(value.clone()).map_err(|error| {
        RpcError::invalid_params_because(serde_json::json!({}), &error.to_string())
    })
}
