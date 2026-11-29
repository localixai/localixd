//! `ai.localix/subagent` against a model (V1): any run of tool calls whose fields the rules read
//! (a tool name, a subagent's type, a report's text, a status, a parent in the `_meta` the update
//! came with) take or miss, seeded so a failure repeats. What must hold, whatever the run:
//!
//! - each update a client is sent carries the word the model reads from it, and none when the
//!   model reads nothing;
//! - nothing of the harness's own `_meta` reaches the client (D4).

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::{Map, Value, json};

use crate::rig::Rig;

/// One tool call's fields, each absent or one of a few values (a number where text is read).
#[derive(Debug, Clone)]
struct Call {
    tool: Option<Value>,
    agent: Option<Value>,
    text: Option<Value>,
    status: Option<Value>,
    parent: Option<Value>,
}

fn one_of(values: Vec<Value>) -> impl Strategy<Value = Option<Value>> {
    prop::option::of(prop::sample::select(values))
}

fn call() -> impl Strategy<Value = Call> {
    (
        one_of(vec![
            json!("spawn"),
            json!("report"),
            json!("read"),
            json!(5),
        ]),
        one_of(vec![json!("explore"), json!(""), json!(3)]),
        one_of(vec![json!("done"), json!(1)]),
        one_of(vec![json!("background"), json!("done")]),
        one_of(vec![json!("c1"), json!(""), json!(7)]),
    )
        .prop_map(|(tool, agent, text, status, parent)| Call {
            tool,
            agent,
            text,
            status,
            parent,
        })
}

impl Call {
    fn update(&self, id: usize) -> Value {
        let mut input = Map::new();
        if let Some(tool) = &self.tool {
            input.insert("tool".to_owned(), tool.clone());
        }
        if let Some(agent) = &self.agent {
            input.insert("agent".to_owned(), agent.clone());
        }
        if let Some(text) = &self.text {
            input.insert("text".to_owned(), text.clone());
        }
        let mut update = json!({ "sessionUpdate": "tool_call", "toolCallId": format!("t{id}"),
            "title": "T", "rawInput": input });
        if let Some(status) = &self.status {
            update["rawOutput"] = json!({ "status": status });
        }
        if let Some(parent) = &self.parent {
            update["_meta"] = json!({ "vendor": { "parent": parent } });
        }
        update
    }

    /// The model's reading: text is a string, or a number as JSON writes it; a type and a report
    /// are strings only; an id and a type are never empty.
    fn word(&self) -> Value {
        let text = |value: &Option<Value>| match value {
            Some(Value::String(text)) => Some(text.clone()),
            Some(Value::Number(number)) => Some(number.to_string()),
            Some(_) | None => None,
        };
        let tool = text(&self.tool);
        let mut word = Map::new();
        if let Some(parent) = text(&self.parent).filter(|id| !id.is_empty()) {
            word.insert("parent".to_owned(), json!(parent));
        }
        if tool.as_deref() == Some("spawn") {
            let name = self
                .agent
                .as_ref()
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty());
            let launch = name.map_or_else(|| json!({}), |name| json!({ "name": name }));
            word.insert("launch".to_owned(), launch);
        }
        if tool.as_deref() == Some("report")
            && let Some(report) = self.text.as_ref().and_then(Value::as_str)
        {
            word.insert("report".to_owned(), json!(report));
        }
        if text(&self.status).as_deref() == Some("background") {
            word.insert("background".to_owned(), json!(true));
        }
        if word.is_empty() {
            Value::Null
        } else {
            Value::Object(word)
        }
    }
}

fn config() -> Config {
    Config {
        cases: 128,
        rng_seed: RngSeed::Fixed(20_261_129),
        failure_persistence: None,
        ..Config::default()
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn each_update_carries_the_word_the_model_reads_and_nothing_of_the_harness(
        calls in prop::collection::vec(call(), 1..12),
    ) {
        let mut rig = Rig::ruled(crate::rules());
        let me = rig.owner();
        rig.new_session(me);
        for (id, call) in calls.iter().enumerate() {
            rig.harness_says("h-1", &call.update(id));
        }
        let told: Vec<Value> = rig
            .notes(me, "session/update")
            .into_iter()
            .map(|note| note["update"].clone())
            .filter(|update| update["sessionUpdate"] == "tool_call")
            .collect();
        prop_assert_eq!(told.len(), calls.len());
        for (update, call) in told.iter().zip(&calls) {
            let meta = &update["_meta"];
            prop_assert!(meta.get("vendor").is_none(), "a harness's key crossed: {}", meta);
            prop_assert_eq!(&meta["ai.localix/subagent"], &call.word());
        }
    }
}
