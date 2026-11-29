//! A v1 harness's `session/update` kinds for the v2 core (ACP v2 migration, "`session/update`
//! variant changes"), with what the translator keeps per session to say them: the message id of
//! the chunks under way, the session's plan id, its options and commands.

use crate::config;
use crate::content;
use crate::ids::{Ids, Made};
use crate::json::{self, Object};
use crate::step::{Loss, Reason};
use crate::tools;
use serde_json::Value;

/// What the translator keeps of one session of a v1 harness.
#[derive(Debug, Clone, Default)]
pub(crate) struct HarnessSession {
    /// The chunk kind under way and the message id made for it.
    chunk: Option<(String, String)>,
    /// The id of the session's one plan, made at its first legacy `plan`.
    plan: Option<String>,
    /// The session's v2 options, a mode option made from v1 `modes` among them.
    pub(crate) options: Vec<Value>,
    /// Whether the mode option was made from v1 `modes` (`config::MODE_ID`).
    pub(crate) modes: bool,
    /// The session's commands as v2 says them, for the setup answer.
    pub(crate) commands: Vec<Value>,
}

impl HarnessSession {
    /// A new turn or setup: the next chunk begins a new message.
    pub(crate) fn turn(&mut self) {
        self.chunk = None;
    }

    /// The options a setup answer gave.
    pub(crate) fn set_options(&mut self, options: Vec<Value>, modes: bool) {
        self.options = options;
        self.modes = modes;
    }
}

/// One v1 update for v2, `None` when it cannot be said.
pub(crate) fn update_up(
    session: &mut HarnessSession,
    ids: &mut Ids,
    update: Value,
    lost: &mut Vec<Loss>,
) -> Option<Value> {
    let kind = json::text(&update, "sessionUpdate")
        .unwrap_or_default()
        .to_owned();
    if !kind.ends_with("_chunk") || kind == "compaction_summary_chunk" {
        session.chunk = None;
    }
    match kind.as_str() {
        "user_message_chunk" | "agent_message_chunk" | "agent_thought_chunk" => {
            Some(chunk_up(session, ids, &kind, update, lost))
        }
        "tool_call" | "tool_call_update" => {
            let mut map = tools::tool_call_up(update, lost);
            map.insert("sessionUpdate".into(), "tool_call_update".into());
            Some(Value::Object(map))
        }
        "plan" => {
            // The legacy checklist as `plan_update` `items` under the session's one plan id
            // ("Plans").
            let id = session
                .plan
                .get_or_insert_with(|| ids.make(Made::Plan))
                .clone();
            let mut plan = Object::new();
            plan.insert("type".into(), "items".into());
            plan.insert("planId".into(), id.into());
            plan.insert(
                "entries".into(),
                update
                    .get("entries")
                    .cloned()
                    .unwrap_or_else(|| Value::Array(Vec::new())),
            );
            let mut map = Object::new();
            map.insert("sessionUpdate".into(), "plan_update".into());
            map.insert("plan".into(), Value::Object(plan));
            json::carry(&update, &mut map, "_meta");
            Some(Value::Object(map))
        }
        "current_mode_update" => mode_up(session, &update, lost),
        "config_option_update" => {
            let options =
                config::options_up(update.get("configOptions").unwrap_or(&Value::Null), lost);
            // The mode option made from `modes` stays while the harness's options have none.
            let kept = if session.modes && config::mode_option(&options).is_none() {
                session
                    .options
                    .iter()
                    .find(|option| json::text(option, "configId") == Some(config::MODE_ID))
                    .cloned()
            } else {
                None
            };
            session.modes = kept.is_some();
            session.options = options;
            session.options.extend(kept);
            let mut map = json::object(update);
            map.insert("configOptions".into(), session.options.clone().into());
            Some(Value::Object(map))
        }
        "available_commands_update" => {
            session.commands =
                config::commands_up(update.get("availableCommands").unwrap_or(&Value::Null));
            let mut map = json::object(update);
            map.insert("availableCommands".into(), session.commands.clone().into());
            Some(Value::Object(map))
        }
        "compaction_summary_chunk" | "session_message_chunk" => Some(block_field_up(update, lost)),
        "session_message" | "compaction_update" => Some(blocks_field_up(update, lost)),
        // The rest are v2's own forms already (`session_info_update`, `usage_update`, `notice`,
        // `plan_update`, `plan_removed`, `subagent_update`; read in both schemas), and a kind of
        // the harness's own passes as v2's open union takes it.
        _ => Some(update),
    }
}

/// A v1 chunk with the `messageId` v2 requires: its own, else the one made for the chunks of the
/// same kind under way, else a new one ("Message IDs are required").
fn chunk_up(
    session: &mut HarnessSession,
    ids: &mut Ids,
    kind: &str,
    update: Value,
    lost: &mut Vec<Loss>,
) -> Value {
    let mut map = json::object(update);
    if map.get("messageId").is_none_or(Value::is_null) {
        let id = match &session.chunk {
            Some((under_way, id)) if under_way == kind => id.clone(),
            Some(_) | None => {
                let id = ids.make(Made::Message);
                session.chunk = Some((kind.to_owned(), id.clone()));
                id
            }
        };
        map.insert("messageId".into(), id.into());
    } else {
        session.chunk = None;
    }
    if let Some(block) = map.remove("content") {
        map.insert("content".into(), content::block_up(block, lost));
    }
    Value::Object(map)
}

/// v1 `current_mode_update` as v2 `config_option_update` with the mode option's new value
/// ("Session modes become config options"); dropped when the session has no mode option.
fn mode_up(session: &mut HarnessSession, update: &Value, lost: &mut Vec<Loss>) -> Option<Value> {
    let Some(mode) = json::get(update, "currentModeId").cloned() else {
        lost.push(Loss::new("current_mode_update", Reason::Malformed));
        return None;
    };
    let id = config::mode_option(&session.options)
        .and_then(|option| json::text(option, "configId"))
        .map(str::to_owned);
    let Some(id) = id else {
        lost.push(Loss::new("current_mode_update", Reason::NotInVersion));
        return None;
    };
    config::set_value(&mut session.options, &id, mode);
    let mut map = Object::new();
    map.insert("sessionUpdate".into(), "config_option_update".into());
    map.insert("configOptions".into(), session.options.clone().into());
    json::carry(update, &mut map, "_meta");
    Some(Value::Object(map))
}

/// An update whose `content` is one block.
fn block_field_up(update: Value, lost: &mut Vec<Loss>) -> Value {
    let mut map = json::object(update);
    if let Some(block) = map.remove("content") {
        map.insert("content".into(), content::block_up(block, lost));
    }
    Value::Object(map)
}

/// An update whose `content` or `summary` is a list of blocks.
fn blocks_field_up(update: Value, lost: &mut Vec<Loss>) -> Value {
    let mut map = json::object(update);
    for key in ["content", "summary"] {
        if let Some(blocks @ Value::Array(_)) = map.remove(key) {
            map.insert(key.into(), content::blocks_up(&blocks, lost).into());
        }
    }
    Value::Object(map)
}
