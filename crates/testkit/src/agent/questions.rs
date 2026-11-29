//! The questions a turn asks its client (TypeScript `fake-script.ts`): a permission, a form and
//! a link to open. A question the turn's cancel withdrew (`$/cancel_request`, sent by the peer)
//! ends the turn as cancelled. A v1 agent puts each in v1's shape (`v1`) and reads the answer as
//! v1 types it.

use super::Quirk;
use super::error::RpcError;
use super::script::{Stop, finish, ls, ls_update, say};
use super::turn::Turn;
use serde_json::{Value, json};

/// What a question came to.
enum Asked {
    Answered(Value),
    Cancelled,
}

/// Asks `method` of the client; a failure after the turn's cancel is the cancel.
async fn asked(turn: &Turn, method: &str, params: Value) -> Result<Asked, RpcError> {
    let v1 = turn.agent.options.has(Quirk::V1);
    let params = if v1 {
        turn.agent.v1.asked(method, params)?
    } else {
        params
    };
    match turn.agent.peer.request(method, params, &turn.abort).await {
        Ok(answer) if v1 => super::v1::answer(method, answer).map(Asked::Answered),
        Ok(answer) => Ok(Asked::Answered(answer)),
        Err(_) if turn.abort.aborted() => Ok(Asked::Cancelled),
        Err(error) => Err(error),
    }
}

/// `permit`: asks to run `ls`; an allow runs it, a reject fails it, either is said.
pub(super) async fn permit(turn: &Turn) -> Result<Stop, RpcError> {
    turn.send(ls_update()).await?;
    let question = json!({
        "sessionId": turn.id,
        "title": "Run ls",
        "subject": { "type": "tool_call", "toolCall": ls() },
        "options": [
            { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
            { "optionId": "always", "name": "Always allow", "kind": "allow_always" },
            { "optionId": "deny", "name": "Deny", "kind": "reject_once" },
        ],
    });
    let answer = asked(turn, "session/request_permission", question).await?;
    let chosen = match &answer {
        Asked::Answered(answer) if answer["outcome"]["outcome"] == "selected" => answer["outcome"]
            ["optionId"]
            .as_str()
            .map(ToOwned::to_owned),
        Asked::Answered(_) | Asked::Cancelled => None,
    };
    let status = |status: &str| json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call-1", "status": status });
    let Some(option_id) = chosen else {
        turn.send(status("cancelled")).await?;
        return Ok(Stop::Cancelled);
    };
    // Only an option offered as an allow approves the call (the v2 rule for `selected`).
    if option_id == "allow" || option_id == "always" {
        finish(turn).await?;
    } else {
        turn.send(status("failed")).await?;
    }
    say(turn, &format!("chose {option_id}")).await?;
    Ok(Stop::EndTurn)
}

/// `ask`: a form for a colour; its answer is said.
pub(super) async fn ask(turn: &Turn) -> Result<Stop, RpcError> {
    let form = json!({
        "sessionId": turn.id,
        "mode": "form",
        "message": "Which colour?",
        "requestedSchema": {
            "type": "object",
            "properties": { "colour": { "type": "string", "title": "Colour" } },
            "required": ["colour"],
        },
    });
    let Asked::Answered(answer) = asked(turn, "elicitation/create", form).await? else {
        return Ok(Stop::Cancelled);
    };
    let action = action(&answer);
    if action == "cancel" {
        return Ok(Stop::Cancelled);
    }
    let content = match answer.get("content") {
        Some(Value::Null) | None => json!({}),
        Some(content) => content.clone(),
    };
    say(turn, &format!("{action} {content}")).await?;
    Ok(Stop::EndTurn)
}

/// `link`: a link to open, as an agent's sign-in to a service would ask, then its completion.
pub(super) async fn link(turn: &Turn) -> Result<Stop, RpcError> {
    let elicitation_id = format!("link-{}", turn.id);
    let question = json!({
        "sessionId": turn.id,
        "mode": "url",
        "elicitationId": elicitation_id,
        "url": "https://example.com/sign-in",
        "message": "Sign in to the service",
    });
    let Asked::Answered(answer) = asked(turn, "elicitation/create", question).await? else {
        return Ok(Stop::Cancelled);
    };
    let complete = json!({ "elicitationId": elicitation_id });
    turn.agent
        .peer
        .notify("elicitation/complete", complete)
        .await?;
    say(turn, &format!("link {}", action(&answer))).await?;
    Ok(Stop::EndTurn)
}

/// An elicitation answer's action as JavaScript prints it.
fn action(answer: &Value) -> String {
    match &answer["action"] {
        Value::String(action) => action.clone(),
        Value::Null => "undefined".into(),
        other @ (Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_)) => {
            other.to_string()
        }
    }
}
