//! What a turn says, in v1: each update the scripts make (in v2's shape, `script.rs`) built as
//! the SDK's `v1::SessionUpdate`, as ACP v1's prompt turn has it. Chunks carry no message id
//! (v1 "Agent reports output"); a whole message of a replay is a chunk per block (v1 session
//! setup, "Loading sessions": the history comes as `user_message_chunk` and
//! `agent_message_chunk`); a tool call's first update is a `tool_call`, the rest
//! `tool_call_update` (v1 "Reporting tool calls", "Updating"); a plan is the legacy `plan` of
//! entries (v1 initialization, "Plan operations": the agent sends `plan` to a client that did not
//! advertise them); a notice only to a client that takes them. A turn's state, the end of a
//! replay and a user message during a live turn have no v1 word and are not said.

use super::{RpcError, V1, parsed, typed};
use agent_client_protocol_schema::v1;
use serde_json::{Map, Value};

impl V1 {
    /// `change`, an update of the session `id`, as the params of the v1 `session/update`s that
    /// say it: none, one, or one per block of a whole message. `replaying`: a `session/load`'s
    /// history is under way, so a user message is history to show, not the live prompt.
    pub(in super::super) fn said(&self, id: &str, change: &Value, replaying: bool) -> Vec<Value> {
        let kind = change["sessionUpdate"].as_str().unwrap_or_default();
        let updates: Vec<v1::SessionUpdate> = match kind {
            "agent_message_chunk" => chunk(change)
                .map(v1::SessionUpdate::AgentMessageChunk)
                .into_iter()
                .collect(),
            "agent_thought_chunk" => chunk(change)
                .map(v1::SessionUpdate::AgentThoughtChunk)
                .into_iter()
                .collect(),
            "user_message" if replaying => whole(change, v1::SessionUpdate::UserMessageChunk),
            "agent_message" => whole(change, v1::SessionUpdate::AgentMessageChunk),
            "tool_call_update" => self.tool(id, change).into_iter().collect(),
            "tool_call_content_chunk" => self.piece(id, change).into_iter().collect(),
            "plan_update" if change["plan"]["type"] == "items" => {
                let entries = parsed::<Vec<v1::PlanEntry>>(&change["plan"]["entries"]).ok();
                entries
                    .map(|entries| v1::SessionUpdate::Plan(v1::Plan::new(entries)))
                    .into_iter()
                    .collect()
            }
            "notice" if self.notices() => same(change).into_iter().collect(),
            // The same shape in both versions: read straight into v1's type.
            "session_info_update" | "usage_update" => same(change).into_iter().collect(),
            _ => Vec::new(),
        };
        updates
            .into_iter()
            .filter_map(|update| typed(&v1::SessionNotification::new(id.to_owned(), update)).ok())
            .collect()
    }

    /// A v2 `tool_call_update`: a v1 `tool_call` when its id is new in the session (titled by its
    /// id when it has no title: v1 requires one), else a v1 `tool_call_update`.
    fn tool(&self, id: &str, change: &Value) -> Option<v1::SessionUpdate> {
        let mut fields = change.as_object()?.clone();
        let content = fields.remove("content");
        // v1 has no `cancelled` tool call: a call that will not run is `failed` (v1 schema
        // `ToolCallStatus`).
        if fields.get("status").and_then(Value::as_str) == Some("cancelled") {
            fields.insert("status".into(), "failed".into());
        }
        let mut update = parsed::<v1::ToolCallUpdate>(&Value::Object(fields)).ok()?;
        let key = (id.to_owned(), update.tool_call_id.to_string());
        let mut tools = self.tools.borrow_mut();
        let first = !tools.contains_key(&key);
        let said = tools.entry(key).or_default();
        if let Some(content) = content.as_ref().and_then(Value::as_array) {
            *said = content.iter().filter_map(item).collect();
            update.fields.content = Some(said.clone());
        }
        Some(if first {
            if update.fields.title.is_none() {
                update.fields.title = Some(update.tool_call_id.to_string());
            }
            v1::SessionUpdate::ToolCall(v1::ToolCall::try_from(update).ok()?)
        } else {
            v1::SessionUpdate::ToolCallUpdate(update)
        })
    }

    /// A v2 `tool_call_content_chunk`: the call's content so far with this piece, as a v1
    /// `tool_call_update`.
    fn piece(&self, id: &str, change: &Value) -> Option<v1::SessionUpdate> {
        let call = change["toolCallId"].as_str()?;
        let piece = item(&change["content"])?;
        let mut all = self
            .tools
            .borrow()
            .get(&(id.to_owned(), call.to_owned()))
            .cloned()
            .unwrap_or_default();
        all.push(piece);
        let mut update = Map::new();
        update.insert("toolCallId".into(), call.into());
        update.insert("content".into(), typed(&all).ok()?);
        let update = Value::Object(update);
        // Said as any other update of the call, so its content is kept for the next one.
        self.tool(id, &update)
    }
}

/// A v2 chunk's content and `_meta`, as v1's `ContentChunk`.
fn chunk(change: &Value) -> Option<v1::ContentChunk> {
    let content = parsed::<v1::ContentBlock>(&change["content"]).ok()?;
    let meta = change.get("_meta").and_then(Value::as_object).cloned();
    Some(v1::ContentChunk::new(content).meta(meta))
}

/// A whole v2 message (`content` a list of blocks) as one v1 chunk per block.
fn whole(
    change: &Value,
    kind: fn(v1::ContentChunk) -> v1::SessionUpdate,
) -> Vec<v1::SessionUpdate> {
    let blocks = change["content"].as_array().map_or(&[][..], Vec::as_slice);
    blocks
        .iter()
        .filter_map(|block| parsed::<v1::ContentBlock>(block).ok())
        .map(|block| kind(v1::ContentChunk::new(block)))
        .collect()
}

/// An update whose shape v1 shares, read as v1's type.
fn same(change: &Value) -> Option<v1::SessionUpdate> {
    parsed::<v1::SessionUpdate>(change).ok()
}

/// A v2 tool call content item as v1's: `content` is the same in both; a diff, which v2 says as
/// the files changed and a patch, is v1's `{path, oldText, newText}` read from its patch (v1
/// prompt turn, "Diffs").
fn item(item: &Value) -> Option<v1::ToolCallContent> {
    if item["type"] != "diff" {
        return parsed::<v1::ToolCallContent>(item).ok();
    }
    let path = item["changes"][0]["path"].as_str()?;
    let (old, new) = sides(item["patch"]["text"].as_str().unwrap_or_default());
    Some(v1::ToolCallContent::Diff(
        v1::Diff::new(path, new).old_text(old),
    ))
}

/// A one-file unified diff's text before and after: its hunks' context and removed lines, and
/// its context and added lines.
fn sides(patch: &str) -> (String, String) {
    let (mut old, mut new) = (String::new(), String::new());
    let hunks = patch.lines().skip_while(|line| !line.starts_with("@@"));
    for line in hunks.filter(|line| !line.starts_with("@@")) {
        let mut chars = line.chars();
        let sign = chars.next();
        let text = chars.as_str();
        if sign != Some('+') {
            old.push_str(text);
            old.push('\n');
        }
        if sign != Some('-') {
            new.push_str(text);
            new.push('\n');
        }
    }
    (old, new)
}

/// A v2 permission question (`title`, a `tool_call` subject, `options`) as v1's
/// `{toolCall, options}` (v1 schema `RequestPermissionRequest`): the tool call is the subject's.
///
/// # Errors
/// `-32603` for a question with no tool call, which v1 cannot ask.
pub(super) fn permission(params: &Value) -> Result<Value, RpcError> {
    let call = &params["subject"]["toolCall"];
    if !call.is_object() {
        return Err(RpcError::other("v1 asks a permission only for a tool call"));
    }
    let call = parsed::<v1::ToolCallUpdate>(call)?;
    let options = parsed::<Vec<v1::PermissionOption>>(&params["options"])?;
    let session = params["sessionId"].as_str().unwrap_or_default().to_owned();
    typed(&v1::RequestPermissionRequest::new(session, call, options))
}
