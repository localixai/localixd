//! What a [`Client`] read of the fake agent's updates: a session's updates, their kinds and
//! text, and the idle `state_update`s that end v2 turns.

use crate::client::Client;
use serde_json::Value;

impl Client {
    /// The idle `state_update` that ends the session's current turn (the `n`th idle).
    pub(crate) fn idle(&mut self, session: &str, nth: usize) -> Value {
        self.until(|client| client.idles(session).len() >= nth);
        self.idles(session)[nth - 1].clone()
    }

    /// Every idle `state_update` of the session.
    pub(crate) fn idles(&self, session: &str) -> Vec<Value> {
        self.of(session)
            .filter(|update| update["sessionUpdate"] == "state_update" && update["state"] == "idle")
            .cloned()
            .collect()
    }

    /// A prompt run to its end: its message id and the idle update.
    pub(crate) fn turn(&mut self, session: &str, text: &str) -> (String, Value) {
        let done = self.idles(session).len();
        let id = self.prompt(session, text);
        let answer = self.answer(id);
        let message_id = answer["result"]["messageId"]
            .as_str()
            .unwrap_or_else(|| panic!("{answer}"));
        let message_id = message_id.to_owned();
        (message_id, self.idle(session, done + 1))
    }

    /// The session's updates.
    pub(crate) fn of<'a>(&'a self, session: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
        self.updates
            .iter()
            .filter(move |note| note["sessionId"] == session)
            .map(|note| &note["update"])
    }

    /// The kinds of the session's updates, in order.
    pub(crate) fn kinds(&self, session: &str) -> Vec<String> {
        self.of(session)
            .map(|update| {
                update["sessionUpdate"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }

    /// The text of the session's messages of one side: `agent`, `user` or `thought`.
    pub(crate) fn text(&self, session: &str, side: &str) -> String {
        let kinds: &[&str] = match side {
            "user" => &["user_message", "user_message_chunk"],
            "thought" => &["agent_thought_chunk"],
            _ => &["agent_message_chunk", "agent_message"],
        };
        let mut text = String::new();
        for update in self
            .of(session)
            .filter(|update| kinds.iter().any(|kind| update["sessionUpdate"] == *kind))
        {
            let blocks = match &update["content"] {
                Value::Array(blocks) => blocks.clone(),
                block @ (Value::Null
                | Value::Bool(_)
                | Value::Number(_)
                | Value::String(_)
                | Value::Object(_)) => {
                    vec![block.clone()]
                }
            };
            for block in blocks {
                text.push_str(block["text"].as_str().unwrap_or_default());
            }
        }
        text
    }
}
