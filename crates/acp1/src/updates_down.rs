//! The core's v2 `session/update` kinds for a v1 client (ACP v2 migration, "`session/update`
//! variant changes", read backwards), with what the translator keeps per session to say them:
//! which tool calls the client has seen and their content so far, the session's options.

use crate::bound::Bounded;
use crate::caps::ClientCaps;
use crate::config;
use crate::content;
use crate::json::{self, Object};
use crate::plans;
use crate::step::{Loss, Reason};
use crate::tools;
use serde_json::{Value, json};

/// Tool calls a session remembers, to tell a v1 `tool_call` from a `tool_call_update`: more than
/// a long turn makes; past it the oldest is forgotten and would be announced again.
const MAX_TOOL_CALLS: usize = 1024;

/// Content items kept per tool call to say `tool_call_content_chunk` as v1's whole `content`:
/// a chunk past it is dropped.
const MAX_TOOL_CONTENT: usize = 256;

/// What the translator keeps of one session of a v1 client.
#[derive(Debug, Clone)]
pub(crate) struct ClientSession {
    /// Tool calls the client has seen → their content as v1 says it, so far.
    tools: Bounded<String, Vec<Value>>,
    /// The session's v2 options, for `session/set_mode` and `current_mode_update`.
    pub(crate) options: Vec<Value>,
}

impl Default for ClientSession {
    fn default() -> Self {
        Self {
            tools: Bounded::new(MAX_TOOL_CALLS),
            options: Vec::new(),
        }
    }
}

/// One v2 update for a v1 client, as the v1 updates that say it (none when it cannot be said).
pub(crate) fn update_down(
    session: &mut ClientSession,
    caps: ClientCaps,
    update: Value,
    lost: &mut Vec<Loss>,
) -> Vec<Value> {
    let kind = json::text(&update, "sessionUpdate")
        .unwrap_or_default()
        .to_owned();
    match kind.as_str() {
        "user_message" => message_down(&update, "user_message_chunk", lost),
        "agent_message" => message_down(&update, "agent_message_chunk", lost),
        "agent_thought" => message_down(&update, "agent_thought_chunk", lost),
        "user_message_chunk" | "agent_message_chunk" | "agent_thought_chunk" => {
            block_field_down(update, lost).into_iter().collect()
        }
        // The prompt lifecycle reads it (`client.rs`); v1 has no such update.
        "state_update" => Vec::new(),
        "replay_complete" => not_said("replay_complete", lost),
        "terminal_update" => not_said("terminal_update", lost),
        "terminal_output_chunk" => not_said("terminal_output_chunk", lost),
        "cursor_update" => not_said("cursor_update", lost),
        "prompt_suggestions_update" => not_said("prompt_suggestions_update", lost),
        "tool_call_update" => tool_down(session, caps, update, lost),
        "tool_call_content_chunk" => tool_chunk_down(session, caps, &update, lost),
        "plan_update" => plans::plan_down(update, caps.plan, lost),
        "plan_removed" => plans::removed_down(update, caps.plan),
        "subagent_update" if caps.subagents => vec![update],
        "session_message" if caps.subagents => vec![blocks_field_down(update, lost)],
        "session_message_chunk" if caps.subagents => {
            block_field_down(update, lost).into_iter().collect()
        }
        "subagent_update" | "session_message" | "session_message_chunk" => {
            no_capability("subagents", lost)
        }
        "notice" if caps.notices => vec![update],
        "notice" => no_capability("notice", lost),
        "compaction_update" if caps.compaction => {
            if json::get(&update, "status").is_none() {
                // v1 requires the status v2 made a patch field (ACP v2 migration, "`session/update`
                // variant changes").
                return not_said("compaction_update.status", lost);
            }
            vec![blocks_field_down(update, lost)]
        }
        "compaction_summary_chunk" if caps.compaction => {
            block_field_down(update, lost).into_iter().collect()
        }
        "compaction_update" | "compaction_summary_chunk" => no_capability("compaction", lost),
        "config_option_update" => options_down(session, caps, &update, lost),
        "available_commands_update" => {
            let commands = config::commands_down(
                update.get("availableCommands").unwrap_or(&Value::Null),
                lost,
            );
            let mut map = json::object(update);
            map.insert("availableCommands".into(), commands.into());
            vec![Value::Object(map)]
        }
        "session_info_update" | "usage_update" => vec![update],
        _ => not_said("session/update", lost),
    }
}

/// Nothing said, a loss at `at`.
fn not_said(at: &'static str, lost: &mut Vec<Loss>) -> Vec<Value> {
    lost.push(Loss::new(at, Reason::NotInVersion));
    Vec::new()
}

/// Nothing said: the client did not advertise what it needs.
fn no_capability(at: &'static str, lost: &mut Vec<Loss>) -> Vec<Value> {
    lost.push(Loss::new(at, Reason::NoCapability));
    Vec::new()
}

/// A whole message as one v1 chunk per content block, under its id; an empty or cleared message
/// has nothing v1 can say ("Whole-message upserts").
fn message_down(update: &Value, chunk: &'static str, lost: &mut Vec<Loss>) -> Vec<Value> {
    let blocks = content::blocks_down(update.get("content").unwrap_or(&Value::Null), lost);
    if blocks.is_empty() {
        lost.push(Loss::new("message.content", Reason::EmptyContent));
    }
    let id = update.get("messageId").cloned().unwrap_or_default();
    blocks
        .into_iter()
        .enumerate()
        .map(|(at, block)| {
            let mut map = Object::new();
            map.insert("sessionUpdate".into(), chunk.into());
            map.insert("messageId".into(), id.clone());
            map.insert("content".into(), block);
            if at == 0 {
                json::carry(update, &mut map, "_meta");
            }
            Value::Object(map)
        })
        .collect()
}

/// An update whose `content` is one block, `None` when v1 cannot say the block.
fn block_field_down(update: Value, lost: &mut Vec<Loss>) -> Option<Value> {
    let block = update.get("content").cloned().unwrap_or_default();
    let block = content::block_down(block, lost)?;
    let mut map = json::object(update);
    map.insert("content".into(), block);
    Some(Value::Object(map))
}

/// An update whose `content` or `summary` is a list of blocks.
fn blocks_field_down(update: Value, lost: &mut Vec<Loss>) -> Value {
    let mut map = json::object(update);
    for key in ["content", "summary"] {
        if let Some(blocks @ Value::Array(_)) = map.remove(key) {
            map.insert(key.into(), content::blocks_down(&blocks, lost).into());
        }
    }
    Value::Object(map)
}

/// A v2 `tool_call_update`: v1's `tool_call` the first time the session sees its id, a
/// `tool_call_update` after ("Tool calls"); its content is kept for later chunks, and dropped
/// once the call has ended.
fn tool_down(
    session: &mut ClientSession,
    caps: ClientCaps,
    update: Value,
    lost: &mut Vec<Loss>,
) -> Vec<Value> {
    let id = json::text(&update, "toolCallId")
        .unwrap_or_default()
        .to_owned();
    let first = session.tools.get(&id).is_none();
    let finished = tools::finished(&update);
    let mut map = tools::tool_call_down(update, first, caps.subagents, lost);
    let kind = if first {
        "tool_call"
    } else {
        "tool_call_update"
    };
    map.insert("sessionUpdate".into(), kind.into());
    let (kept, evicted) = session.tools.entry(&id, Vec::new);
    if let Some(Value::Array(items)) = map.get("content") {
        kept.clone_from(items);
    }
    if finished {
        kept.clear();
    }
    if evicted {
        lost.push(Loss::new("tool_call_update", Reason::OverBound));
    }
    vec![Value::Object(map)]
}

/// A v2 `tool_call_content_chunk` as v1's whole content so far: a `tool_call` when the call is
/// new, else a `tool_call_update` ("Streaming tool-call content").
fn tool_chunk_down(
    session: &mut ClientSession,
    caps: ClientCaps,
    update: &Value,
    lost: &mut Vec<Loss>,
) -> Vec<Value> {
    let id = json::text(update, "toolCallId")
        .unwrap_or_default()
        .to_owned();
    let item = update.get("content").cloned().unwrap_or_default();
    let Some(item) = content::tool_content_down(item, caps.subagents, lost) else {
        return Vec::new();
    };
    let first = session.tools.get(&id).is_none();
    let (kept, evicted) = session.tools.entry(&id, Vec::new);
    if evicted {
        lost.push(Loss::new("tool_call_content_chunk", Reason::OverBound));
    }
    if kept.len() >= MAX_TOOL_CONTENT {
        lost.push(Loss::new("tool_call_content_chunk", Reason::OverBound));
        return Vec::new();
    }
    kept.push(item);
    let mut map = Object::new();
    if first {
        map.insert("sessionUpdate".into(), "tool_call".into());
        map.insert("title".into(), id.clone().into());
    } else {
        map.insert("sessionUpdate".into(), "tool_call_update".into());
    }
    map.insert("toolCallId".into(), id.into());
    map.insert("content".into(), kept.clone().into());
    json::carry(update, &mut map, "_meta");
    vec![Value::Object(map)]
}

/// `config_option_update` renamed for v1, and `current_mode_update` when the mode option's value
/// changed (v1 clients may follow modes alone, `protocol_v1_session-modes`).
fn options_down(
    session: &mut ClientSession,
    caps: ClientCaps,
    update: &Value,
    lost: &mut Vec<Loss>,
) -> Vec<Value> {
    let options = update
        .get("configOptions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mode_of = |options: &[Value]| {
        config::mode_option(options).and_then(|option| json::get(option, "currentValue").cloned())
    };
    let before = mode_of(&session.options);
    let after = mode_of(&options);
    let said = config::options_down(&options, caps.booleans, lost);
    session.options = options;
    let mut map = Object::new();
    map.insert("sessionUpdate".into(), "config_option_update".into());
    map.insert("configOptions".into(), said.into());
    json::carry(update, &mut map, "_meta");
    let mut updates = vec![Value::Object(map)];
    if let Some(mode) = after.filter(|after| before.as_ref() != Some(after)) {
        updates.push(json!({ "sessionUpdate": "current_mode_update", "currentModeId": mode }));
    }
    updates
}
