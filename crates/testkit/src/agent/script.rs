//! What a turn does, by its prompt's first word (TypeScript `fake-script.ts`): `say`, `think`,
//! `tool`, `permit`, `background [ms]`, `ask`, `link`, `slow [n] [gapMs]`, `edit`, `plan`,
//! `notice [title]`, `meta`, `usage`, `limit <window> <used> [resets]`, `subagent`, `crash`,
//! `fail`; anything else is echoed. An error is the turn's failure, which its runner reports in the idle
//! `state_update`.

use super::background::background;
use super::error::RpcError;
use super::questions::{ask, link, permit};
use super::store::{Entry, Role};
use super::turn::Turn;
use serde_json::{Value, json};
use std::rc::Rc;
use std::time::Duration;

/// How a script ends a turn; a failure is the runner's to report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    /// It ran to its end.
    EndTurn,
    /// A cancel stopped it.
    Cancelled,
}

/// The tool call `tool` and `permit` make.
pub(super) fn ls() -> Value {
    json!({ "toolCallId": "call-1", "title": "Run ls", "kind": "execute", "status": "pending" })
}

/// `ls()` as an upsert with its input.
pub(super) fn ls_update() -> Value {
    let mut update = ls();
    update["sessionUpdate"] = "tool_call_update".into();
    update["rawInput"] = json!({ "command": "ls" });
    update
}

/// Runs one turn's prompt by its first word.
pub(super) async fn run(turn: &Turn, text: &str) -> Result<Stop, RpcError> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let (command, rest) = words
        .split_first()
        .map_or(("", &[][..]), |(first, rest)| (*first, rest));
    let untitled = turn.session.borrow().title.is_none();
    if untitled {
        let title = first_units(text, 40);
        turn.session.borrow_mut().title = Some(title.clone());
        turn.send(json!({ "sessionUpdate": "session_info_update", "title": title }))
            .await?;
    }
    let tail = rest.join(" ");
    match command {
        "say" => say(turn, &tail).await.map(|()| Stop::EndTurn),
        "think" => {
            let message_id = turn.id_of('r');
            let thought = json!({
                "sessionUpdate": "agent_thought_chunk",
                "messageId": message_id,
                "content": { "type": "text", "text": tail },
            });
            turn.send(thought).await?;
            say(turn, "done").await.map(|()| Stop::EndTurn)
        }
        "tool" => {
            turn.send(ls_update()).await?;
            finish(turn).await.map(|()| Stop::EndTurn)
        }
        "permit" => permit(turn).await,
        "background" => background(turn, number(rest.first(), 50.0)).await,
        "ask" => ask(turn).await,
        "link" => link(turn).await,
        "slow" => slow(turn, number(rest.first(), 10.0), number(rest.get(1), 10.0)).await,
        "edit" => said(turn, edit(turn)).await,
        "plan" => said(turn, plan()).await,
        "notice" => {
            let title = if tail.is_empty() {
                "Heads up"
            } else {
                tail.as_str()
            };
            said(
                turn,
                json!({ "sessionUpdate": "notice", "severity": "warning", "title": title }),
            )
            .await
        }
        "meta" => said(turn, meta(turn)).await,
        "usage" => {
            let usage = json!({
                "sessionUpdate": "usage_update",
                "used": 1200,
                "size": 200_000,
                "cost": { "amount": 0.01, "currency": "USD" },
            });
            said(turn, usage).await
        }
        "limit" => limit(turn, rest).await,
        "subagent" => super::subagent::subagent(turn).await,
        "crash" => {
            // A process exits 3 mid-turn: nothing more of this turn is sent.
            turn.agent.crashed.abort();
            std::future::pending().await
        }
        "fail" => Err(RpcError::internal(json!({
            "reason": "scripted failure",
            "_meta": { "vendor.example/secret": "x", "traceparent": "t" },
        }))),
        _ => say(turn, text).await.map(|()| Stop::EndTurn),
    }
}

/// An agent message as chunks of one message, split after each space, kept in the history.
pub(super) async fn say(turn: &Turn, text: &str) -> Result<(), RpcError> {
    let message_id = turn.id_of('a');
    for word in after_spaces(text) {
        let chunk = json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": message_id,
            "content": { "type": "text", "text": word },
        });
        turn.send(chunk).await?;
    }
    let entry = Entry {
        role: Role::Agent,
        text: text.to_owned(),
        message_id: Some(message_id),
    };
    Rc::make_mut(&mut turn.session.borrow_mut().history).push(entry);
    Ok(())
}

/// The tool call run and finished: `in_progress`, one streamed content item, `completed`.
pub(super) async fn finish(turn: &Turn) -> Result<(), RpcError> {
    let status = |status: &str| json!({ "sessionUpdate": "tool_call_update", "toolCallId": "call-1", "status": status });
    turn.send(status("in_progress")).await?;
    let content = json!({
        "sessionUpdate": "tool_call_content_chunk",
        "toolCallId": "call-1",
        "content": { "type": "content", "content": { "type": "text", "text": "a.txt" } },
    });
    turn.send(content).await?;
    turn.send(status("completed")).await
}

/// A made-up vendor's word on one plan window in the update's own `_meta`, as a harness whose
/// definition has `limits` says it: `limit <window> <used> [resets]`.
async fn limit(turn: &Turn, rest: &[&str]) -> Result<Stop, RpcError> {
    let mut word = json!({
        "kind": rest.first().copied().unwrap_or_default(),
        "used": number(rest.get(1), 0.0),
    });
    if let Some(resets) = rest.get(2).and_then(|text| text.parse::<u64>().ok()) {
        word["resets"] = json!(resets);
    }
    let usage = json!({
        "sessionUpdate": "usage_update",
        "used": 1200,
        "size": 200_000,
        "_meta": { "vendor.example/limit": word },
    });
    said(turn, usage).await
}

async fn said(turn: &Turn, update: Value) -> Result<Stop, RpcError> {
    turn.send(update).await.map(|()| Stop::EndTurn)
}

/// `count` chunks of one message, `gap_ms` apart, stopping at a cancel.
async fn slow(turn: &Turn, count: f64, gap_ms: f64) -> Result<Stop, RpcError> {
    let message_id = turn.id_of('a');
    let mut index = 0_u32;
    while f64::from(index) < count {
        if turn.abort.aborted() {
            return Ok(Stop::Cancelled);
        }
        let chunk = json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": message_id,
            "content": { "type": "text", "text": format!("{index} ") },
        });
        turn.send(chunk).await?;
        if gap_ms > 0.0 {
            tokio::time::sleep(Duration::from_secs_f64(gap_ms / 1000.0)).await;
        }
        index += 1;
    }
    Ok(if turn.abort.aborted() {
        Stop::Cancelled
    } else {
        Stop::EndTurn
    })
}

/// A file changed by a tool call, as a diff with its patch.
fn edit(turn: &Turn) -> Value {
    let path = format!("{}/a.txt", turn.session.borrow().cwd);
    json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "edit-1",
        "title": "Edit a.txt",
        "kind": "edit",
        "status": "completed",
        "locations": [{ "path": path, "line": 1 }],
        "content": [{
            "type": "diff",
            "changes": [{ "operation": "modify", "path": path }],
            "patch": { "format": "git_patch", "text": "--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-old\n+new\n" },
        }],
    })
}

fn plan() -> Value {
    json!({
        "sessionUpdate": "plan_update",
        "plan": {
            "type": "items",
            "planId": "plan-1",
            "entries": [
                { "content": "Read the code", "priority": "high", "status": "completed" },
                { "content": "Change it", "priority": "medium", "status": "in_progress" },
            ],
        },
    })
}

fn meta(turn: &Turn) -> Value {
    json!({
        "sessionUpdate": "agent_message_chunk",
        "messageId": turn.id_of('a'),
        "content": { "type": "text", "text": "m", "_meta": { "vendor.example/inner": 1 } },
        "_meta": { "vendor.example/secret": "x", "ai.localix/kept": 2, "traceparent": "t" },
    })
}

/// A word as JavaScript's `Number` reads it, `default` when absent (NaN when not a number).
fn number(word: Option<&&str>, default: f64) -> f64 {
    word.map_or(default, |word| word.parse().unwrap_or(f64::NAN))
}

/// `text.split(/(?<= )/)`: pieces that each end after a space, the last what is left (one empty
/// piece for an empty text).
fn after_spaces(text: &str) -> Vec<&str> {
    let mut pieces: Vec<&str> = text.split_inclusive(' ').collect();
    if pieces.is_empty() {
        pieces.push("");
    }
    pieces
}

/// `text.slice(0, units)`: the first `units` UTF-16 code units, a character cut in half left out.
fn first_units(text: &str, units: usize) -> String {
    let mut taken = 0;
    text.chars()
        .take_while(|one| {
            taken += one.len_utf16();
            taken <= units
        })
        .collect()
}
