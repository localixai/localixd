//! `ai.localix/subagent` through the whole core: `alpha`'s rules read a launch, its type and its
//! background in the update, a subagent's parent in the `_meta` the update came with, and a
//! report; the harness's own `_meta` keys never reach a client (D4), and `beta`, without rules,
//! is never marked.

use serde_json::{Value, json};

use crate::rig::Rig;

/// The `session/update`s `me` was sent, by their tool call id, taken.
fn told(rig: &mut Rig, me: localixd_core::ConnId) -> Vec<Value> {
    rig.notes(me, "session/update")
        .into_iter()
        .filter(|note| note["update"]["toolCallId"].is_string())
        .map(|note| note["update"].clone())
        .collect()
}

#[test]
fn a_launch_its_work_and_its_report_are_marked_and_the_harness_meta_is_cut() {
    let mut rig = Rig::ruled(crate::rules());
    let me = rig.owner();
    rig.new_session(me);
    rig.harness_says(
        "h-1",
        &json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": "Spawn",
            "rawInput": { "tool": "spawn", "agent": "explore" } }),
    );
    rig.harness_says(
        "h-1",
        &json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1",
            "rawOutput": { "status": "background" } }),
    );
    rig.harness_says(
        "h-1",
        &json!({ "sessionUpdate": "tool_call", "toolCallId": "c2", "title": "Read",
            "rawInput": { "tool": "read" },
            "_meta": { "vendor": { "parent": "c1" }, "traceparent": "00-t" } }),
    );
    rig.harness_says(
        "h-1",
        &json!({ "sessionUpdate": "tool_call", "toolCallId": "c3", "title": "Report",
            "rawInput": { "tool": "report", "text": "found it" },
            "_meta": { "vendor": { "parent": "c1" } } }),
    );
    let told = told(&mut rig, me);
    let words: Vec<(Value, Value)> = told
        .iter()
        .map(|update| {
            let meta = &update["_meta"];
            assert!(
                meta.get("vendor").is_none(),
                "a harness's key crossed: {meta}"
            );
            (
                update["toolCallId"].clone(),
                meta["ai.localix/subagent"].clone(),
            )
        })
        .collect();
    assert_eq!(
        words,
        vec![
            (json!("c1"), json!({ "launch": { "name": "explore" } })),
            (json!("c1"), json!({ "background": true })),
            (json!("c2"), json!({ "parent": "c1" })),
            (json!("c3"), json!({ "parent": "c1", "report": "found it" })),
        ]
    );
    assert_eq!(
        told[2]["_meta"]["traceparent"], "00-t",
        "a trace key crosses"
    );
}

#[test]
fn a_harness_without_subagent_rules_marks_nothing() {
    let mut rig = Rig::new();
    let me = rig.owner();
    rig.new_session(me);
    rig.harness_says(
        "h-1",
        &json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": "Spawn",
            "rawInput": { "tool": "spawn", "agent": "explore" },
            "_meta": { "vendor": { "parent": "c0" } } }),
    );
    for update in told(&mut rig, me) {
        assert!(update["_meta"].get("ai.localix/subagent").is_none());
    }
}
