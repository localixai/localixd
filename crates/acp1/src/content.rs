//! Content between the versions: content blocks, a tool call's content items and its locations.
//! The five block types are the same in both (ACP v2 migration, "Content blocks"); v2's union is
//! open, v1's closed (`v1.schema.json` `$defs/ContentBlock`, a `oneOf` of five), so a v2 block of
//! another type cannot be said to a v1 party.

use crate::caps::ClientCaps;
use crate::json::{self, Object};
use crate::step::{Loss, Reason};
use serde_json::{Value, json};

/// The block types v1 has (`v1.schema.json` `$defs/ContentBlock`).
const V1_BLOCKS: [&str; 5] = ["text", "image", "audio", "resource_link", "resource"];

/// The audience roles v1 has (`v1.schema.json` `$defs/Role`, closed); v2's are open.
const V1_ROLES: [&str; 2] = ["assistant", "user"];

/// A v1 block for v2: an annotation `priority` outside 0..=1 and a negative `resource_link`
/// `size` are dropped, since v2 bounds the one and makes the other unsigned (ACP v2 migration,
/// "Content blocks").
pub(crate) fn block_up(block: Value, lost: &mut Vec<Loss>) -> Value {
    let mut map = json::object(block);
    if let Some(Value::Object(notes)) = map.get_mut("annotations") {
        let wrong = notes
            .get("priority")
            .and_then(Value::as_f64)
            .is_some_and(|priority| !(0.0..=1.0).contains(&priority));
        if wrong {
            notes.remove("priority");
            lost.push(Loss::new("annotations.priority", Reason::UnknownValue));
        }
    }
    if map
        .get("size")
        .and_then(Value::as_i64)
        .is_some_and(|size| size < 0)
    {
        map.remove("size");
        lost.push(Loss::new("resource_link.size", Reason::UnknownValue));
    }
    Value::Object(map)
}

/// A v2 block for v1, or `None` for a type v1 does not have; audience roles v1 does not have
/// are dropped.
pub(crate) fn block_down(block: Value, lost: &mut Vec<Loss>) -> Option<Value> {
    let known = json::text(&block, "type").is_some_and(|kind| V1_BLOCKS.contains(&kind));
    if !known {
        lost.push(Loss::new("content", Reason::UnknownValue));
        return None;
    }
    let mut map = json::object(block);
    if let Some(Value::Object(notes)) = map.get_mut("annotations")
        && let Some(Value::Array(roles)) = notes.get_mut("audience")
    {
        let before = roles.len();
        roles.retain(|role| role.as_str().is_some_and(|role| V1_ROLES.contains(&role)));
        if roles.len() < before {
            lost.push(Loss::new("annotations.audience", Reason::UnknownValue));
        }
    }
    Some(Value::Object(map))
}

/// v2 blocks for v1, the ones v1 cannot say left out.
pub(crate) fn blocks_down(blocks: &Value, lost: &mut Vec<Loss>) -> Vec<Value> {
    let Some(blocks) = blocks.as_array() else {
        return Vec::new();
    };
    blocks
        .iter()
        .filter_map(|block| block_down(block.clone(), lost))
        .collect()
}

/// v1 blocks for v2.
pub(crate) fn blocks_up(blocks: &Value, lost: &mut Vec<Loss>) -> Vec<Value> {
    let Some(blocks) = blocks.as_array() else {
        return Vec::new();
    };
    blocks
        .iter()
        .map(|block| block_up(block.clone(), lost))
        .collect()
}

/// A v1 tool call content item for v2 (`v1.schema.json` `$defs/ToolCallContent` →
/// `schema.unstable.json` `$defs/ToolCallContent`). A diff becomes one file change, `add` when
/// v1 gave no old text and `modify` otherwise, with no patch: there is no mechanical mapping
/// ("Diff content"). A terminal is v1's client-run one, which the daemon never gave, so it is
/// dropped ("Client file system and terminal execution removed").
pub(crate) fn tool_content_up(item: Value, lost: &mut Vec<Loss>) -> Option<Value> {
    match json::text(&item, "type") {
        Some("content") => {
            let mut map = json::object(item);
            if let Some(block) = map.remove("content") {
                map.insert("content".into(), block_up(block, lost));
            }
            Some(Value::Object(map))
        }
        Some("diff") => {
            lost.push(Loss::new("diff", Reason::Diff));
            let operation = if json::get(&item, "oldText").is_some() {
                "modify"
            } else {
                "add"
            };
            let path = item.get("path").cloned().unwrap_or(Value::Null);
            let mut map = Object::new();
            map.insert("type".into(), "diff".into());
            map.insert(
                "changes".into(),
                json!([{ "operation": operation, "path": path }]),
            );
            json::carry(&item, &mut map, "_meta");
            Some(Value::Object(map))
        }
        Some("terminal") => {
            lost.push(Loss::new("terminal", Reason::Terminal));
            None
        }
        Some(_) | None => Some(item),
    }
}

/// A v2 tool call content item for v1, or `None` when v1 cannot say it. A diff becomes a text
/// block: its `patch.text` when it has one, else its changes listed, as the migration guide asks
/// a v1 client to render it ("Diff content"). A display terminal is v2's own ("Agent-owned
/// terminal display"): only a client that takes `ai.localix/terminals` keeps it, with its output
/// in `_ai.localix/session/terminal`; a `session` item needs v1's `subagents` capability.
pub(crate) fn tool_content_down(
    item: Value,
    caps: ClientCaps,
    lost: &mut Vec<Loss>,
) -> Option<Value> {
    match json::text(&item, "type") {
        Some("content") => {
            let block = item.get("content").cloned().unwrap_or(Value::Null);
            let block = block_down(block, lost)?;
            let mut map = json::object(item);
            map.insert("content".into(), block);
            Some(Value::Object(map))
        }
        Some("diff") => {
            lost.push(Loss::new("diff", Reason::Diff));
            let text = item
                .get("patch")
                .and_then(|patch| json::text(patch, "text"))
                .map_or_else(|| changes_listed(&item), str::to_owned);
            Some(json!({ "type": "content", "content": { "type": "text", "text": text } }))
        }
        Some("terminal") if caps.terminals => Some(item),
        Some("terminal") => {
            lost.push(Loss::new("terminal", Reason::Terminal));
            None
        }
        Some("session") if caps.subagents => Some(item),
        Some("session") => {
            lost.push(Loss::new("session", Reason::NoCapability));
            None
        }
        Some(_) | None => {
            lost.push(Loss::new("tool_call.content", Reason::UnknownValue));
            None
        }
    }
}

/// A diff's changes, one per line: `<operation> <path>`, `<operation> <old> -> <path>` for a
/// move or a copy.
fn changes_listed(diff: &Value) -> String {
    let Some(changes) = diff.get("changes").and_then(Value::as_array) else {
        return String::new();
    };
    let lines: Vec<String> = changes
        .iter()
        .map(|change| {
            let operation = json::text(change, "operation").unwrap_or("change");
            let path = json::text(change, "path").unwrap_or("");
            match json::text(change, "oldPath") {
                Some(old) => format!("{operation} {old} -> {path}"),
                None => format!("{operation} {path}"),
            }
        })
        .collect();
    lines.join("\n")
}

/// A v1 location for v2: `line: 0` dropped, since v2 lines start at 1 ("Tool calls").
pub(crate) fn location_up(location: Value, lost: &mut Vec<Loss>) -> Value {
    let mut map = json::object(location);
    if map.get("line").and_then(Value::as_u64) == Some(0) {
        map.remove("line");
        lost.push(Loss::new("location.line", Reason::LineZero));
    }
    json::drop_nulls(&mut map);
    Value::Object(map)
}
