//! `background <ms>` (TypeScript `fake-background.ts`): a tool call that goes on after the turn,
//! as a background subagent or task does. The turn ends listing it (v2
//! `state_update.background`); `ms` later it finishes and the session reports no background
//! work left. Its updates do not wait for a replay, as the TypeScript fake's do not; they go out
//! as every update does (`Agent::update`), so a v1 agent says them in v1.

use super::error::RpcError;
use super::script::Stop;
use super::turn::Turn;
use serde_json::json;
use std::rc::Rc;
use std::time::Duration;

/// Starts the work and lists it on the turn.
pub(super) async fn background(turn: &Turn, ms: f64) -> Result<Stop, RpcError> {
    let agent = Rc::clone(&turn.agent);
    let started = json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "bg-1",
        "title": "Watch the build",
        "kind": "execute",
        "status": "in_progress",
    });
    let id = turn.id.clone();
    agent.update(&id, started).await?;
    *turn.background.borrow_mut() = Some(json!([{ "type": "tool_call", "toolCallId": "bg-1" }]));
    // `setTimeout` takes a delay that is not a positive number as none.
    let after = if ms.is_finite() && ms > 0.0 {
        Duration::from_secs_f64(ms / 1000.0)
    } else {
        Duration::ZERO
    };
    tokio::task::spawn_local(async move {
        tokio::time::sleep(after).await;
        let completed = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "bg-1", "status": "completed" });
        let idle = json!({ "sessionUpdate": "state_update", "state": "idle", "stopReason": "end_turn", "background": [] });
        for update in [completed, idle] {
            if agent.update(&id, update).await.is_err() {
                // The connection is gone; the work ends with it.
                return;
            }
        }
    });
    Ok(Stop::EndTurn)
}
