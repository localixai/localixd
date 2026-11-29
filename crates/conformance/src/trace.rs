//! A run's conversation, message by message, both ways: what the golden files hold.

use serde_json::Value;

/// Which way a message went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Direction {
    /// From the client (the suite) to the daemon.
    ToDaemon,
    /// From the daemon to the client.
    FromDaemon,
}

impl Direction {
    const fn label(self) -> &'static str {
        match self {
            Self::ToDaemon => "to-daemon",
            Self::FromDaemon => "from-daemon",
        }
    }
}

/// Every message of a run, in the order the client saw them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trace {
    messages: Vec<(Direction, Value)>,
}

impl Trace {
    /// Adds a message.
    pub fn push(&mut self, direction: Direction, message: Value) {
        self.messages.push((direction, message));
    }

    /// Every message, in the order the client saw them, with the way it went: for a case that
    /// checks what the daemon did not send.
    pub fn messages(&self) -> impl Iterator<Item = (Direction, &Value)> {
        self.messages
            .iter()
            .map(|(direction, message)| (*direction, message))
    }

    /// The trace as JSON lines, with the values at `noise` (JSON pointers into a message: an
    /// epoch, a time) replaced by `"<noise>"`, and every string found at `ids` (pointers to a
    /// random id, a temporary folder) renamed `<id:N>` by its first appearance, wherever in the
    /// trace it appears again: two runs of one daemon read the same, and that the answer names the
    /// session the notice named is still checked. Noise and ids are named per case and only ever
    /// narrowed (never a whole message). Every object's keys are written in the order of their
    /// names ([`sort_keys`]); messages and array items keep their order.
    #[must_use]
    pub fn lines(&self, noise: &[&str], ids: &[&str]) -> String {
        self.lines_unordered(noise, ids, &[])
    }

    /// As [`Trace::lines`], and each array found at `unordered` (a pointer into a message) is
    /// sorted by its elements' text after the noise and the ids are written: for an array whose
    /// order the contract leaves open, such as sessions of one moment in a list.
    #[must_use]
    pub fn lines_unordered(&self, noise: &[&str], ids: &[&str], unordered: &[&str]) -> String {
        let mut names: Vec<String> = Vec::new();
        for (_, message) in &self.messages {
            for pointer in ids {
                if let Some(Value::String(found)) = message.pointer(pointer)
                    && !names.contains(found)
                {
                    names.push(found.clone());
                }
            }
        }
        let mut text = String::new();
        for (direction, message) in &self.messages {
            let mut message = message.clone();
            for pointer in noise {
                if let Some(value) = message.pointer_mut(pointer) {
                    *value = Value::String("<noise>".into());
                }
            }
            rename(&mut message, &names);
            sort_keys(&mut message);
            for pointer in unordered {
                if let Some(Value::Array(items)) = message.pointer_mut(pointer) {
                    items.sort_by_cached_key(Value::to_string);
                }
            }
            let line = serde_json::json!({ "dir": direction.label(), "msg": message });
            text.push_str(&line.to_string());
            text.push('\n');
        }
        text
    }
}

/// Every object of `value` with its keys in the order of their names. The order a serializer
/// happens to write an object's keys in is noise (V3): a client may rely on the values and on
/// the order of messages and of array items, never on the order of keys.
fn sort_keys(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.values_mut().for_each(sort_keys);
            fields.sort_keys();
        }
        Value::Array(items) => items.iter_mut().for_each(sort_keys),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// Every string of `value` that is one of `names` becomes `<id:N>`, N its place there from 1.
fn rename(value: &mut Value, names: &[String]) {
    match value {
        Value::String(text) => {
            if let Some(at) = names.iter().position(|name| name == text) {
                *text = format!("<id:{}>", at + 1);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| rename(item, names)),
        Value::Object(fields) => fields.values_mut().for_each(|item| rename(item, names)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lines_of(message: Value) -> String {
        let mut trace = Trace::default();
        trace.push(Direction::FromDaemon, message);
        trace.lines(&[], &[])
    }

    /// Two messages that differ only in the order of their keys, at any depth, read the same; the
    /// order of array items still tells two apart.
    #[test]
    fn key_order_is_not_compared_and_array_order_is() {
        let written = json!({ "b": 1, "a": { "y": [{ "q": 1, "p": 2 }], "x": 0 } });
        let other = json!({ "a": { "x": 0, "y": [{ "p": 2, "q": 1 }] }, "b": 1 });
        assert_eq!(lines_of(written), lines_of(other));
        assert_ne!(
            lines_of(json!({ "a": [1, 2] })),
            lines_of(json!({ "a": [2, 1] }))
        );
    }
}
