//! The official ACP schemas of the TypeScript SDK 2.9.1, copied into
//! `crates/contracts/schema/acp-sdk/`: v2's unstable draft (`schema.unstable.json`), the daemon's own
//! model, and stable v1 (`v1.schema.json`), what a v1 client or harness speaks through the
//! translator (`crates/acp1`). They are checked with the lab's flowschema: every message must match
//! the schema of the version its connection speaks (D3), whichever way it goes. A whole message is checked against the envelope, and
//! its params or result against the type the schema names for its method (`x-method`, `x-side`,
//! the side that handles the method): a JSON-RPC response carries no method, so the envelope
//! alone lets any result through (the test below shows it). A method of ours, and every
//! `ai.localix/*` key in a `_meta`, is checked against the daemon's own contract ([`ours`]).

mod ours;

pub(crate) use ours::contract;

use crate::Direction;
use flowschema::Schema;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// What a message is, in the schema's names of its types.
const KINDS: [&str; 3] = ["Request", "Response", "Notification"];

/// The schema, compiled once: the envelope, and one schema per method's type.
pub(crate) struct Acp {
    /// The schema as read, for a shape of it named on its own ([`Acp::def_mismatches`]).
    doc: Value,
    envelope: Schema,
    /// (side, kind, method) → the schema of that message's params or result.
    by_method: BTreeMap<(String, &'static str, String), Schema>,
}

impl Acp {
    fn new(doc: &Value) -> Self {
        let mut by_method = BTreeMap::new();
        if let Some(defs) = doc["$defs"].as_object() {
            for (name, def) in defs {
                let (Some(method), Some(side)) = (def["x-method"].as_str(), def["x-side"].as_str())
                else {
                    continue;
                };
                let Some(kind) = KINDS.iter().find(|kind| name.ends_with(*kind)) else {
                    continue;
                };
                let mut one = doc.clone();
                if let Some(root) = one.as_object_mut() {
                    root.retain(|key, _| key == "$defs" || key == "$schema");
                    root.insert("$ref".into(), json!(format!("#/$defs/{name}")));
                }
                by_method.insert(
                    (side.to_owned(), *kind, method.to_owned()),
                    Schema::new(&one),
                );
            }
        }
        Self {
            doc: doc.clone(),
            envelope: Schema::new(doc),
            by_method,
        }
    }

    /// Who sends a request or a notification of `method`, read from the side that handles it
    /// (`x-side`): a client sends what the agent handles. `None` for a method the schema does not
    /// name, or one both sides handle (`$/cancel_request`).
    pub(crate) fn sender(&self, method: &str) -> Option<Direction> {
        let (side, ..) = self
            .by_method
            .keys()
            .find(|(_, kind, name)| *kind != "Response" && name == method)?;
        match side.as_str() {
            "agent" => Some(Direction::ToDaemon),
            "client" => Some(Direction::FromDaemon),
            _ => None,
        }
    }

    /// What does not match the shape `$defs/<def>` in `value`; `None` when the schema has no
    /// shape of that name.
    pub(crate) fn def_mismatches(&self, def: &str, value: &Value) -> Option<Vec<String>> {
        self.doc["$defs"].get(def)?;
        let one = json!({
            "$schema": self.doc["$schema"],
            "$defs": self.doc["$defs"],
            "$ref": format!("#/$defs/{def}"),
        });
        Some(Schema::new(&one).mismatches(value))
    }

    /// What does not match in a message a daemon sent; `answering` is the method of the request
    /// a response answers.
    pub(crate) fn mismatches(&self, message: &Value, answering: Option<&str>) -> Vec<String> {
        self.mismatches_of(Direction::FromDaemon, message, answering)
    }

    /// What does not match in a message that went `direction` (from the daemon, an agent, or to
    /// it, from its client); `answering` is the method of the request a response answers.
    pub(crate) fn mismatches_of(
        &self,
        direction: Direction,
        message: &Value,
        answering: Option<&str>,
    ) -> Vec<String> {
        let mut found = self.envelope.mismatches(message);
        // `x-side` names the side that handles a method: the receiver of a request or a
        // notification, the sender of the response to one.
        let (sender, receiver) = match direction {
            Direction::FromDaemon => ("agent", "client"),
            Direction::ToDaemon => ("client", "agent"),
        };
        let method = message.get("method").and_then(Value::as_str);
        let typed = match (method, answering) {
            (Some(method), _) if message.get("id").is_some() => {
                Some((receiver, "Request", method, &message["params"]))
            }
            (Some(method), _) => Some((receiver, "Notification", method, &message["params"])),
            (None, Some(method)) if message.get("result").is_some() => {
                Some((sender, "Response", method, &message["result"]))
            }
            (None, _) => None,
        };
        if let Some((side, kind, method, body)) = typed {
            if let Some(schema) = self
                .by_method
                .get(&(side.to_owned(), kind, method.to_owned()))
            {
                let typed = schema.mismatches(body).into_iter();
                found.extend(typed.map(|mismatch| format!("{method}: {mismatch}")));
            } else if method.starts_with(ours::PREFIX) {
                found.extend(contract().mismatches(direction, kind, method, body));
            }
        }
        found.extend(contract().meta_mismatches(message));
        found
    }
}

/// Stable ACP v1's schema, read and compiled once for the whole run.
pub(crate) fn acp_v1() -> &'static Acp {
    static SCHEMA: OnceLock<Acp> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        let text = include_str!("../../contracts/schema/acp-sdk/v1.schema.json");
        let json: Value = serde_json::from_str(text).unwrap();
        Acp::new(&json)
    })
}

/// ACP v2's schema, read and compiled once for the whole run.
pub(crate) fn acp_v2() -> &'static Acp {
    static SCHEMA: OnceLock<Acp> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        let text = include_str!("../../contracts/schema/acp-sdk/schema.unstable.json");
        let json: Value = serde_json::from_str(text).unwrap();
        Acp::new(&json)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The check is not vacuous: a v2 answer to `initialize` passes; the same answer with a field
    /// of the wrong type passes the envelope but not its method's type; a message of no ACP
    /// shape fails the envelope.
    #[test]
    fn the_schema_tells_an_acp_v2_answer_from_others() {
        let acp = acp_v2();
        let answer = json!({
            "jsonrpc": "2.0", "id": 1,
            "result": { "protocolVersion": 2, "info": { "name": "x", "version": "1" } }
        });
        assert_eq!(
            acp.mismatches(&answer, Some("initialize")),
            Vec::<String>::new()
        );
        let mut wrong = answer;
        wrong["result"]["protocolVersion"] = json!("two");
        assert!(
            acp.envelope.matches(&wrong),
            "the envelope alone lets it through"
        );
        assert_ne!(
            acp.mismatches(&wrong, Some("initialize")),
            Vec::<String>::new()
        );
        assert_ne!(
            acp.mismatches(&json!({ "hello": "world" }), None),
            Vec::<String>::new()
        );
    }

    /// A client's request is checked as the agent's side handles it: a v1-shaped
    /// `session/set_config_option` (a bare value, no `type`) fails, the v2 one passes; and a
    /// client's answer to a permission is checked as the client's side.
    #[test]
    fn a_clients_messages_are_checked_by_the_side_that_handles_them() {
        let acp = acp_v2();
        let set = |value: Value| {
            let mut params = json!({ "sessionId": "s", "configId": "model" });
            if let (Some(params), Some(value)) = (params.as_object_mut(), value.as_object()) {
                params.extend(value.clone());
            }
            json!({ "jsonrpc": "2.0", "id": 3, "method": "session/set_config_option", "params": params })
        };
        let v2 = set(json!({ "type": "id", "value": "fast" }));
        let v1 = set(json!({ "value": "fast" }));
        assert_eq!(
            acp.mismatches_of(Direction::ToDaemon, &v2, None),
            Vec::<String>::new()
        );
        assert_ne!(
            acp.mismatches_of(Direction::ToDaemon, &v1, None),
            Vec::<String>::new()
        );
        let allow = json!({ "jsonrpc": "2.0", "id": 0, "result": {
            "outcome": { "outcome": "selected", "optionId": "allow" } } });
        let bare = json!({ "jsonrpc": "2.0", "id": 0, "result": { "optionId": "allow" } });
        let asked = Some("session/request_permission");
        assert_eq!(
            acp.mismatches_of(Direction::ToDaemon, &allow, asked),
            Vec::<String>::new()
        );
        assert_ne!(
            acp.mismatches_of(Direction::ToDaemon, &bare, asked),
            Vec::<String>::new()
        );
    }
}
