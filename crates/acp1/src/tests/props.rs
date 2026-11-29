//! Seeded properties (V1). (1) v2 → v1 → v2 is the identity on the translatable subset: the
//! core's session updates said to a v1 client and read back from a v1 harness, and the core's
//! requests said to a v1 harness and read back from a v1 client. The subset is what both
//! versions say alike: chunks with a `messageId` and text blocks; a tool call announced with a
//! title, then patched, with a v1 kind and status, text content and locations from line 1, no
//! `null`; `items` plans with v1 priorities and statuses (to a client that advertised `plan`);
//! `command` commands with `text` input; usage and session info; `session/new` with stdio servers
//! that give `args` and `env`; prompts of text without an idempotency key; listing. (2) Any v1
//! update, built with the schema crate's v1 types, is said to the core without a panic and as a
//! v2-valid frame.

use super::rig::{self, ask, note};
use agent_client_protocol_schema::v1;
use localixd_contracts::frame::{Inbound, ToClient, ToHarness};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::{Value, json};

fn config() -> Config {
    Config {
        cases: 256,
        rng_seed: RngSeed::Fixed(20_261_129),
        failure_persistence: None,
        ..Config::default()
    }
}

fn word() -> impl Strategy<Value = String> {
    "[a-z]{1,6}"
}

fn text_block() -> impl Strategy<Value = Value> {
    word().prop_map(|text| json!({ "type": "text", "text": text }))
}

/// A v2 update of the translatable subset, numbered so tool call ids stay apart.
fn v2_update(n: usize) -> impl Strategy<Value = Value> {
    let kinds = prop::sample::select(vec!["read", "edit", "execute", "other"]);
    let statuses = prop::sample::select(vec!["pending", "in_progress", "completed", "failed"]);
    prop_oneof![
        (prop::sample::select(vec!["user_message_chunk", "agent_message_chunk", "agent_thought_chunk"]), word(), text_block())
            .prop_map(|(kind, id, block)| json!({ "sessionUpdate": kind, "messageId": id, "content": block })),
        (word(), kinds, statuses, text_block(), 1..50u32).prop_map(move |(title, kind, status, block, line)| json!({
            "sessionUpdate": "tool_call_update", "toolCallId": format!("t{n}"), "title": title, "kind": kind,
            "status": status, "content": [{ "type": "content", "content": block }],
            "locations": [{ "path": "/a", "line": line }],
        })),
        (word(), prop::sample::select(vec!["high", "low"]), prop::sample::select(vec!["pending", "completed"]))
            .prop_map(|(content, priority, status)| json!({ "sessionUpdate": "plan_update",
                "plan": { "type": "items", "planId": "p", "entries": [{ "content": content, "priority": priority, "status": status }] } })),
        (word(), word()).prop_map(|(name, hint)| json!({ "sessionUpdate": "available_commands_update",
            "availableCommands": [{ "type": "command", "name": name, "description": "d", "input": { "type": "text", "hint": hint } }] })),
        (0..1000u64, 1000..2000u64).prop_map(|(used, size)| json!({ "sessionUpdate": "usage_update", "used": used, "size": size })),
        word().prop_map(|title| json!({ "sessionUpdate": "session_info_update", "title": title })),
    ]
}

fn updates() -> impl Strategy<Value = Vec<Value>> {
    (1..12usize).prop_flat_map(|len| (0..len).map(v2_update).collect::<Vec<_>>())
}

/// A v1 update the schema crate's types make.
fn v1_update() -> impl Strategy<Value = v1::SessionUpdate> {
    let block = || word().prop_map(|text| v1::ContentBlock::Text(v1::TextContent::new(text)));
    let content = prop_oneof![
        block().prop_map(|block| v1::ToolCallContent::Content(v1::Content::new(block))),
        (word(), proptest::option::of(word())).prop_map(|(new, old)| v1::ToolCallContent::Diff(
            v1::Diff::new("/f", new).old_text(old)
        )),
        word().prop_map(|id| v1::ToolCallContent::Terminal(v1::Terminal::new(id))),
    ];
    let kind = prop::sample::select(vec![
        v1::ToolKind::Read,
        v1::ToolKind::Edit,
        v1::ToolKind::Think,
    ]);
    let status = prop::sample::select(vec![
        v1::ToolCallStatus::Pending,
        v1::ToolCallStatus::Failed,
    ]);
    prop_oneof![
        (block(), proptest::option::of(word())).prop_map(|(block, id)| {
            let chunk = v1::ContentChunk::new(block);
            v1::SessionUpdate::AgentMessageChunk(match id {
                Some(id) => chunk.message_id(v1::MessageId::new(id)),
                None => chunk,
            })
        }),
        block().prop_map(|block| v1::SessionUpdate::UserMessageChunk(v1::ContentChunk::new(block))),
        (
            word(),
            word(),
            kind,
            status,
            prop::collection::vec(content, 0..3),
            proptest::option::of(0..3u32)
        )
            .prop_map(|(id, title, kind, status, content, line)| {
                v1::SessionUpdate::ToolCall(
                    v1::ToolCall::new(id, title)
                        .kind(kind)
                        .status(status)
                        .content(content)
                        .locations(vec![v1::ToolCallLocation::new("/f").line(line)]),
                )
            },),
        (word(), proptest::option::of(word())).prop_map(|(id, title)| {
            v1::SessionUpdate::ToolCallUpdate(v1::ToolCallUpdate::new(
                id,
                v1::ToolCallUpdateFields::new().title(title),
            ))
        }),
        word().prop_map(|content| v1::SessionUpdate::Plan(v1::Plan::new(vec![
            v1::PlanEntry::new(
                content,
                v1::PlanEntryPriority::Low,
                v1::PlanEntryStatus::InProgress
            ),
        ]))),
        (word(), word()).prop_map(
            |(name, description)| v1::SessionUpdate::AvailableCommandsUpdate(
                v1::AvailableCommandsUpdate::new(vec![v1::AvailableCommand::new(
                    name,
                    description
                )]),
            )
        ),
        (0..10u64, 10..20u64).prop_map(|(used, size)| v1::SessionUpdate::UsageUpdate(
            v1::UsageUpdate::new(used, size)
        )),
    ]
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn updates_said_to_v1_and_read_back_are_the_same(changes in updates()) {
        let mut client = rig::client(json!({ "plan": {} }));
        let mut harness = rig::harness(json!({}));
        for change in changes {
            let params = rig::update("s1", change.clone());
            let down = client.to_client(ToClient::Notify { method: "session/update", params });
            rig::checked_to_client(&down, None);
            let mut back = Vec::new();
            for frame in down.on {
                let ToClient::Notify { method, params } = frame else { continue };
                let up = harness.from_harness(note(method, params));
                rig::checked_from_harness(&up, None);
                back.extend(rig::updates_to_core(&up.on));
            }
            prop_assert_eq!(back, vec![change]);
        }
    }

    #[test]
    fn requests_said_to_v1_and_read_back_are_the_same(cwd in "/[a-z]{1,8}", text in word(), name in word()) {
        let mut harness = rig::harness(json!({ "sessionCapabilities": { "list": {} } }));
        let mut client = rig::client(json!({}));
        let requests = [
            ("session/new", json!({ "cwd": cwd, "mcpServers": [{ "type": "stdio", "name": name, "command": "/bin/x", "args": [], "env": [] }] })),
            ("session/prompt", json!({ "sessionId": "s1", "prompt": [{ "type": "text", "text": text }] })),
            ("session/list", json!({ "cwd": cwd })),
            ("auth/login", json!({ "methodId": name })),
        ];
        for (n, (method, params)) in (1u64..).zip(requests) {
            let down = harness.to_harness(ToHarness::Request { ask: ask(n), method, params: params.clone() });
            rig::checked_to_harness(&down, Some(method));
            let [ToHarness::Request { method: v1_method, params: v1_params, .. }] = down.on.as_slice() else {
                return Err(TestCaseError::fail(format!("{down:?}")));
            };
            let up = client.from_client(rig::request(n, v1_method, v1_params.clone()));
            rig::checked_from_client(&up, Some(method));
            let [Inbound::Request { method: again, params: back, .. }] = up.on.as_slice() else {
                return Err(TestCaseError::fail(format!("{up:?}")));
            };
            prop_assert_eq!((again.as_str(), back), (method, &params));
        }
    }

    #[test]
    fn any_v1_update_is_said_as_valid_v2(changes in prop::collection::vec(v1_update(), 1..16)) {
        let mut harness = rig::harness(json!({}));
        for change in changes {
            let params = serde_json::to_value(v1::SessionNotification::new("s1", change)).unwrap();
            let step = harness.from_harness(note("session/update", params));
            rig::checked_from_harness(&step, None);
            prop_assert!(step.on.len() <= 1);
        }
    }

    #[test]
    fn any_json_gives_a_step(method in prop::sample::select(vec![
        "initialize", "session/new", "session/prompt", "session/update", "session/resume",
        "session/set_mode", "session/set_config_option", "session/request_permission", "_x",
    ]), params in any_json()) {
        let mut client = rig::client(json!({}));
        let _ = client.from_client(rig::request(1, method, params.clone()));
        let _ = client.from_client(note(method, params.clone()));
        let mut harness = rig::harness(json!({ "loadSession": true }));
        let _ = harness.from_harness(rig::request(1, method, params.clone()));
        let _ = harness.from_harness(note(method, params.clone()));
        let _ = harness.from_harness(Inbound::Answer { ask: ask(1), result: Ok(params) });
    }
}

/// Any JSON a few levels deep, keys from the protocol's own.
fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        word().prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 32, 6, |inner| {
        let keys = prop::sample::select(vec![
            "sessionId",
            "update",
            "sessionUpdate",
            "content",
            "type",
            "prompt",
            "toolCallId",
            "status",
            "options",
            "configOptions",
            "protocolVersion",
            "messageId",
            "text",
            "entries",
        ]);
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
            prop::collection::btree_map(keys, inner, 0..6).prop_map(|map| Value::Object(
                map.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
            )),
        ]
    })
}
