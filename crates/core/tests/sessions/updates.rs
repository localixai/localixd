//! The updates a test's harness sends, as ACP v2 has them.

use serde_json::{Value, json};

/// An agent's text chunk of message `message`.
pub(crate) fn chunk(message: &str, text: &str) -> Value {
    json!({ "sessionUpdate": "agent_message_chunk", "messageId": message, "content": { "type": "text", "text": text } })
}

/// A person's whole message.
pub(crate) fn person(message: &str, text: &str) -> Value {
    json!({ "sessionUpdate": "user_message", "messageId": message, "content": [{ "type": "text", "text": text }] })
}

/// A whole message of the agent.
pub(crate) fn said(message: &str, text: &str) -> Value {
    json!({ "sessionUpdate": "agent_message", "messageId": message, "content": [{ "type": "text", "text": text }] })
}

pub(crate) fn state(state: &str) -> Value {
    json!({ "sessionUpdate": "state_update", "state": state })
}

/// The text of an update, whatever its kind.
pub(crate) fn text(note: &Value) -> String {
    let content = &note["update"]["content"];
    content["text"]
        .as_str()
        .or_else(|| content[0]["text"].as_str())
        .unwrap_or_default()
        .to_owned()
}
