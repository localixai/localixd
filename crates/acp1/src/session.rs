//! Session setup between the versions (ACP v2 migration, "Session setup and lifecycle" and "MCP
//! server configuration"): v2 tags every MCP server with a `type` (stdio had none in v1), drops
//! SSE, makes `mcpServers`, `args`, `env` and `headers` optional; `session/load` became
//! `session/resume` with `replayFrom: {type: "start"}`; setup answers carry `configOptions` and
//! `availableCommands` and no `modes`.

use crate::config;
use crate::json::{self, Object};
use crate::step::{Loss, Reason};
use serde_json::{Value, json};

/// v1 MCP servers for v2: a stdio server (no `type` in v1) gets `type: "stdio"`; SSE, which v2
/// removed, is dropped.
fn servers_up(servers: Option<&Value>, lost: &mut Vec<Loss>) -> Vec<Value> {
    let Some(servers) = servers.and_then(Value::as_array) else {
        return Vec::new();
    };
    servers
        .iter()
        .filter_map(|server| match json::text(server, "type") {
            Some("sse") => {
                lost.push(Loss::new("mcpServers.sse", Reason::NotInVersion));
                None
            }
            Some(_) => Some(server.clone()),
            None => {
                let mut map = json::object(server.clone());
                map.insert("type".into(), "stdio".into());
                Some(Value::Object(map))
            }
        })
        .collect()
}

/// v2 MCP servers for v1: stdio loses its `type` and gets `args`/`env` (required in v1), HTTP
/// gets `headers`; another type (v2's `acp`, a future one) has no v1 form.
fn servers_down(servers: Option<&Value>, lost: &mut Vec<Loss>) -> Vec<Value> {
    let Some(servers) = servers.and_then(Value::as_array) else {
        return Vec::new();
    };
    servers
        .iter()
        .filter_map(|server| {
            let mut map = json::object(server.clone());
            match json::text(server, "type") {
                Some("stdio") => {
                    map.remove("type");
                    for key in ["args", "env"] {
                        if map.get(key).is_none_or(Value::is_null) {
                            map.insert(key.into(), json!([]));
                        }
                    }
                }
                Some("http") => {
                    if map.get("headers").is_none_or(Value::is_null) {
                        map.insert("headers".into(), json!([]));
                    }
                }
                Some(_) | None => {
                    lost.push(Loss::new("mcpServers.type", Reason::NotInVersion));
                    return None;
                }
            }
            Some(Value::Object(map))
        })
        .collect()
}

/// A v1 client's `session/new` or `session/resume` params for v2.
pub(crate) fn setup_up(params: &Value, lost: &mut Vec<Loss>) -> Value {
    let mut map = json::object(params.clone());
    let servers = servers_up(params.get("mcpServers"), lost);
    map.insert("mcpServers".into(), servers.into());
    Value::Object(map)
}

/// A v1 client's `session/load` params as v2 `session/resume` with replay from the start
/// ("`session/load` is gone. `session/resume` does both").
pub(crate) fn load_up(params: &Value, lost: &mut Vec<Loss>) -> Value {
    let mut map = json::object(setup_up(params, lost));
    map.insert("replayFrom".into(), json!({ "type": "start" }));
    Value::Object(map)
}

/// The core's `session/new` or `session/resume` params for a v1 harness: `mcpServers` required
/// in v1, `replayFrom` (the method says it) and v2's initial `configOptions` removed.
pub(crate) fn setup_down(params: &Value, lost: &mut Vec<Loss>) -> Value {
    let mut map = json::object(params.clone());
    let servers = servers_down(params.get("mcpServers"), lost);
    map.insert("mcpServers".into(), servers.into());
    map.remove("replayFrom");
    if map
        .remove("configOptions")
        .is_some_and(|options| !options.is_null())
    {
        lost.push(Loss::new("configOptions", Reason::NotInVersion));
    }
    json::drop_nulls(&mut map);
    Value::Object(map)
}

/// A v2 setup answer as v1 says it, with the v2 options and commands it held.
pub(crate) struct SetupDown {
    /// v1's answer: `configOptions` renamed, `modes` made from the mode option.
    pub(crate) answer: Value,
    /// The v2 options, kept for `session/set_mode` and `current_mode_update`.
    pub(crate) options: Vec<Value>,
    /// The commands as v1 says them, sent as `available_commands_update` after the answer.
    pub(crate) commands: Vec<Value>,
}

/// The core's answer to a setup request for a v1 client (`v1.schema.json`
/// `$defs/NewSessionResponse`, `LoadSessionResponse`, `ResumeSessionResponse`).
pub(crate) fn answer_down(result: &Value, booleans: bool, lost: &mut Vec<Loss>) -> SetupDown {
    let options = result
        .get("configOptions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut answer = Object::new();
    json::carry(result, &mut answer, "sessionId");
    if !options.is_empty() {
        let said = config::options_down(&options, booleans, lost);
        answer.insert("configOptions".into(), said.into());
    }
    if let Some(modes) = config::modes_down(&options) {
        answer.insert("modes".into(), modes);
    }
    json::carry(result, &mut answer, "_meta");
    let commands = config::commands_down(
        result.get("availableCommands").unwrap_or(&Value::Null),
        lost,
    );
    SetupDown {
        answer: Value::Object(answer),
        options,
        commands,
    }
}

/// A v1 harness's setup answer for the core: `configOptions` renamed, a mode option made from
/// `modes` when its options have none of category `mode`, the commands it sent so far.
pub(crate) fn answer_up(
    result: &Value,
    commands: Option<&Vec<Value>>,
    lost: &mut Vec<Loss>,
) -> (Value, Vec<Value>, Option<Value>) {
    let mut options = config::options_up(result.get("configOptions").unwrap_or(&Value::Null), lost);
    let synthesized = if config::mode_option(&options).is_some() {
        None
    } else {
        result.get("modes").and_then(config::mode_option_up)
    };
    if let Some(mode) = &synthesized {
        options.push(mode.clone());
    }
    let mut answer = Object::new();
    json::carry(result, &mut answer, "sessionId");
    if !options.is_empty() {
        answer.insert("configOptions".into(), options.clone().into());
    }
    if let Some(commands) = commands.filter(|commands| !commands.is_empty()) {
        answer.insert("availableCommands".into(), commands.clone().into());
    }
    json::carry(result, &mut answer, "_meta");
    (Value::Object(answer), options, synthesized)
}
