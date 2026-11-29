//! The daemon's own contract, `ai.localix.schema.json` (`crates/contracts/tests/fixtures/`): the
//! methods named `_ai.localix/*` a client calls (`x-methods`), the one the daemon calls on a client
//! (`x-client-methods`), the notifications it sends (`x-notifications`), and the shape under each
//! `ai.localix/*` key of a `_meta` (`x-meta`, any of the places a key is used).

use crate::Direction;
use flowschema::Schema;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// What every method of ours is named with.
pub(super) const PREFIX: &str = "_ai.localix/";

/// What every `_meta` key of ours is named with.
const META_PREFIX: &str = "ai.localix/";

/// The contract, compiled once.
pub(crate) struct Ours {
    /// The contract as read, for a shape of it named on its own ([`Ours::def_mismatches`]).
    doc: Value,
    /// (who sent it, kind, method) → the schema of that message's params or result.
    by_method: BTreeMap<(Direction, &'static str, String), Schema>,
    /// `_meta` key → the schema of its value.
    meta: BTreeMap<String, Schema>,
}

impl Ours {
    fn new(doc: &Value) -> Self {
        let one = |schema: Value| with_defs(doc, &schema);
        let mut by_method = BTreeMap::new();
        let ways = [
            ("x-methods", Direction::ToDaemon, Direction::FromDaemon),
            (
                "x-client-methods",
                Direction::FromDaemon,
                Direction::ToDaemon,
            ),
        ];
        for (table, asks, answers) in ways {
            for (name, method) in entries(&doc[table]) {
                by_method.insert(
                    (asks, "Request", name.clone()),
                    one(method["params"].clone()),
                );
                by_method.insert((answers, "Response", name), one(method["result"].clone()));
            }
        }
        for (name, note) in entries(&doc["x-notifications"]) {
            let key = (Direction::FromDaemon, "Notification", name);
            by_method.insert(key, one(note["params"].clone()));
        }
        let meta = entries(&doc["x-meta"])
            .map(|(key, places)| {
                let schemas: Vec<Value> = places
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|place| place["schema"].clone())
                    .collect();
                (key, one(json!({ "anyOf": schemas })))
            })
            .collect();
        Self {
            doc: doc.clone(),
            by_method,
            meta,
        }
    }

    /// Who sends a request or a notification of ours named `method`: a client calls `x-methods`,
    /// the daemon calls `x-client-methods` and sends `x-notifications`.
    pub(crate) fn sender(&self, method: &str) -> Option<Direction> {
        self.by_method
            .keys()
            .find(|(_, kind, name)| *kind != "Response" && name == method)
            .map(|(direction, ..)| *direction)
    }

    /// What does not match in `value` under the contract's shape `$defs/<def>`, or under the
    /// `_meta` key `def` when it is one of ours; `None` when the contract names neither.
    pub(crate) fn def_mismatches(&self, def: &str, value: &Value) -> Option<Vec<String>> {
        if let Some(schema) = self.meta.get(def) {
            return Some(schema.mismatches(value));
        }
        self.doc["$defs"].get(def)?;
        let shape = with_defs(&self.doc, &json!({ "$ref": format!("#/$defs/{def}") }));
        Some(shape.mismatches(value))
    }

    /// What does not match in the `data` of an error answer whose code the contract names
    /// (`x-errors`): `-32003` and `-32011`. Any other error says nothing here.
    pub(crate) fn error_mismatches(&self, message: &Value) -> Vec<String> {
        let error = &message["error"];
        let Some(code) = error["code"].as_i64() else {
            return Vec::new();
        };
        let entry = &self.doc["x-errors"][code.to_string()];
        if !entry.is_object() {
            return Vec::new();
        }
        let data = with_defs(&self.doc, &entry["data"]);
        let found = data.mismatches(&error["data"]).into_iter();
        found
            .map(|mismatch| format!("error {code} data: {mismatch}"))
            .collect()
    }

    /// What does not match in the params or result (`body`) of a method of ours.
    pub(super) fn mismatches(
        &self,
        direction: Direction,
        kind: &'static str,
        method: &str,
        body: &Value,
    ) -> Vec<String> {
        let Some(schema) = self.by_method.get(&(direction, kind, method.to_owned())) else {
            return vec![format!(
                "{method}: no {kind} of this name goes this way in ai.localix.schema.json"
            )];
        };
        // JSON-RPC lets a call leave its params out; ours read that as `{}`.
        let empty = json!({});
        let body = if body.is_null() && kind != "Response" {
            &empty
        } else {
            body
        };
        let found = schema.mismatches(body).into_iter();
        found
            .map(|mismatch| format!("{method}: {mismatch}"))
            .collect()
    }

    /// What does not match under a `_meta` key of ours, at any depth of `message`.
    pub(super) fn meta_mismatches(&self, message: &Value) -> Vec<String> {
        let mut found = Vec::new();
        self.walk(message, &mut found);
        found
    }

    fn walk(&self, value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(fields) => {
                if let Some(Value::Object(meta)) = fields.get("_meta") {
                    for (key, under) in meta.iter().filter(|(key, _)| key.starts_with(META_PREFIX))
                    {
                        if let Some(schema) = self.meta.get(key) {
                            let mismatches = schema.mismatches(under).into_iter();
                            found.extend(
                                mismatches.map(|mismatch| format!("_meta {key}: {mismatch}")),
                            );
                        }
                    }
                }
                fields.values().for_each(|inner| self.walk(inner, found));
            }
            Value::Array(items) => items.iter().for_each(|item| self.walk(item, found)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }
}

/// `schema` compiled with the shapes of the contract `doc` beside it.
fn with_defs(doc: &Value, schema: &Value) -> Schema {
    let mut root = Map::new();
    root.insert("$schema".into(), doc["$schema"].clone());
    root.insert("$defs".into(), doc["$defs"].clone());
    root.insert("allOf".into(), json!([schema]));
    Schema::new(&Value::Object(root))
}

/// The entries of one of the contract's tables, by name.
fn entries(table: &Value) -> impl Iterator<Item = (String, &Value)> {
    table
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, entry)| (name.clone(), entry))
}

/// The contract, read and compiled once for the whole run.
pub(crate) fn contract() -> &'static Ours {
    static CONTRACT: OnceLock<Ours> = OnceLock::new();
    CONTRACT.get_or_init(|| {
        let text = include_str!("../../../contracts/tests/fixtures/ai.localix.schema.json");
        let json: Value = serde_json::from_str(text).unwrap();
        Ours::new(&json)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contract's check is not vacuous: a usage list answer of the right shape passes and one
    /// of another fails; a harness picked by a malformed id fails under `_meta`; a method of ours
    /// the contract does not name fails.
    #[test]
    fn the_contract_tells_its_shapes_from_others() {
        let ours = contract();
        let usage = "_ai.localix/usage/list";
        let good = json!({ "usage": [] });
        assert_eq!(
            ours.mismatches(Direction::FromDaemon, "Response", usage, &good),
            Vec::<String>::new()
        );
        let flat = json!({ "usage": [{ "harness": "x" }] });
        assert_ne!(
            ours.mismatches(Direction::FromDaemon, "Response", usage, &flat),
            Vec::<String>::new()
        );
        let pick =
            |id: &str| json!({ "params": { "_meta": { "ai.localix/harness": { "id": id } } } });
        assert_eq!(ours.meta_mismatches(&pick("fake")), Vec::<String>::new());
        assert_ne!(
            ours.meta_mismatches(&pick("Not An Id")),
            Vec::<String>::new()
        );
        assert_ne!(
            ours.mismatches(
                Direction::ToDaemon,
                "Request",
                "_ai.localix/nothing",
                &json!({})
            ),
            Vec::<String>::new()
        );
    }
}
