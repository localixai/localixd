//! `subagent`: a subagent run inside the session, marked as a harness whose definition has
//! `subagents` marks it: a launching tool call (`rawInput.tool` `spawn_agent`, its type at
//! `rawInput.agent`), the subagent's own call and its report (each naming its launch in the
//! update's `_meta`, `vendor.example/agent.parent`), and the launch going on in the background
//! (`rawOutput.status`). The daemon reads these by the rules a case gives it; the fake knows
//! nothing of them.

use super::error::RpcError;
use super::script::Stop;
use super::turn::Turn;
use serde_json::json;

/// The launch, its subagent's work and report, and its background, in order.
pub(super) async fn subagent(turn: &Turn) -> Result<Stop, RpcError> {
    let parent = json!({ "vendor.example/agent": { "parent": "agent-1" } });
    let updates = [
        json!({ "sessionUpdate": "tool_call", "toolCallId": "agent-1", "title": "Explore",
            "kind": "other", "status": "in_progress",
            "rawInput": { "tool": "spawn_agent", "agent": "explore" } }),
        json!({ "sessionUpdate": "tool_call", "toolCallId": "agent-1-read", "title": "Read a.txt",
            "kind": "read", "status": "completed", "_meta": parent }),
        json!({ "sessionUpdate": "tool_call", "toolCallId": "agent-1-report", "title": "Report",
            "kind": "other", "status": "completed",
            "rawInput": { "tool": "agent_report", "report": "a.txt holds one line" },
            "_meta": parent }),
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "agent-1",
            "status": "completed", "rawOutput": { "status": "running_in_background" } }),
    ];
    for update in updates {
        turn.send(update).await?;
    }
    Ok(Stop::EndTurn)
}
