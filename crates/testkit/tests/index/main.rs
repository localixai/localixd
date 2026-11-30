//! The session list, as the Bun daemon's `daemon-session-index.test.ts` and
//! `daemon-session-list.test.ts` hold it (site/content/docs/protocol.md "The list"), on the core alone: listed
//! from memory, a slow harness pending and then told, a project's folder, outside writes read
//! again and quiet, a client that comes back; and the list patched from its changes equal to a
//! fresh one and to the harnesses' own sessions after any sequence of events (V1).
//!
//! PORTED (`daemon-session-index.test.ts`): "the session list from memory" › "once read,
//! listing asks no harness however often it is asked", "a slow harness does not hold the list:
//! the others answer, it is pending, then told", "a harness's first read ends with what is
//! still pending, after its sessions, once", "cwd keeps a project's folder and the folders
//! inside it, not a sibling"; "outside writes" › "a session written outside is read again, and
//! only it is told", "a session made and one deleted outside are told as made and deleted"; "a
//! client that comes back" › "is given only the changes it missed after its cursor, or told to
//! read again" (a session made where Bun renames one: rename is not the list's). PORTED
//! (`daemon-session-list.test.ts`): "the session list kept by events" › "made, renamed and
//! deleted reach every client that may list it, and no other" (made), "a session made outside is
//! heard from the folder its harness keeps sessions in"; "a list patched from events" › "equals
//! a fresh list and the harnesses own files after any sequence of events" (`model.rs`, with a
//! slow harness and a moving clock). PORTED (`listing.test.ts`): "pages of the session list" ›
//! both. The cases that need live turns ("the daemon's own turns read nothing", "a turn of many
//! chunks is told at its edges only", "waiting while a permission is open") need the fake
//! harness's turns: the conformance suite's.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a broken fixture is the test's failure"
)]

mod driver;
mod ends;
mod failed;
mod fault;
mod heard;
mod model;
mod outside;
mod store;

use driver::{ALPHA, BETA, Daemon, harness};
use heard::meta_of;
use localixd_contracts::access::DeviceGrant;
use serde_json::{Value, json};

pub(crate) fn owner() -> DeviceGrant {
    DeviceGrant::owner()
}

/// The sessions of a list's entries, their ids.
pub(crate) fn ids(entries: &[Value]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| entry["sessionId"].as_str().unwrap_or("").to_owned())
        .collect()
}

#[test]
fn once_read_listing_asks_no_harness_however_often_it_is_asked() {
    let mut daemon = Daemon::new();
    for _ in 0..3 {
        daemon.agent(ALPHA).new_session("/work");
    }
    let client = daemon.client(owner());
    daemon.hold(ALPHA);
    daemon.hold(BETA);
    // The first list starts the read and answers at once with what is known: nothing yet.
    let first = daemon.list(client, json!({}));
    assert_eq!(meta_of(&first)["partial"], true);
    assert_eq!(first["sessions"], json!([]));
    daemon.release(ALPHA);
    daemon.release(BETA);
    let asked: usize = daemon.lists_asked.values().sum();
    for _ in 0..5 {
        let page = daemon.list(client, json!({}));
        assert_eq!(page["sessions"].as_array().map(Vec::len), Some(3));
        assert!(meta_of(&page).get("partial").is_none(), "{page}");
    }
    assert_eq!(daemon.lists_asked.values().sum::<usize>(), asked);
    // What the read found was told as made, to the client that listed early.
    let ops: Vec<Value> = daemon
        .changes(client)
        .iter()
        .map(|c| c["op"].clone())
        .collect();
    assert_eq!(ops, vec![json!("created"); 3]);
}

#[test]
fn a_slow_harness_does_not_hold_the_list_it_is_pending_then_told() {
    let mut daemon = Daemon::new();
    daemon.agent(ALPHA).new_session("/work");
    daemon.agent(BETA).new_session("/late");
    daemon.hold(BETA);
    let client = daemon.client(owner());
    daemon.list(client, json!({}));
    assert_eq!(daemon.changes(client).len(), 1);
    let page = daemon.list(client, json!({}));
    let harnesses: Vec<Value> = page["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["_meta"]["ai.localix/harness"].clone())
        .collect();
    assert_eq!(harnesses, vec![json!({ "id": "alpha", "name": "Alpha" })]);
    assert_eq!(meta_of(&page)["partial"], true);
    assert_eq!(meta_of(&page)["pending"], json!(["beta"]));
    daemon.release(BETA);
    let changes = daemon.changes(client);
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[1]["session"]["cwd"], "/late");
    assert!(
        meta_of(&daemon.list(client, json!({})))
            .get("partial")
            .is_none()
    );
}

#[test]
fn a_harness_first_read_ends_with_what_is_still_pending_after_its_sessions_once() {
    let mut daemon = Daemon::new();
    daemon.agent(ALPHA).new_session("/work");
    daemon.agent(BETA).new_session("/late");
    daemon.hold(BETA);
    let client = daemon.client(owner());
    let only_alpha = daemon.client(DeviceGrant {
        harnesses: Some(vec![harness(ALPHA)]),
        ..owner()
    });
    let cursor = meta_of(&daemon.list(client, json!({})))["cursor"].clone();
    let pendings = |daemon: &Daemon, conn| daemon.heard(conn, "_ai.localix/sessions/pending");
    // `alpha` was read: `beta` is left, and a device that may not list `beta` waits for nothing.
    assert_eq!(pendings(&daemon, client).len(), 1);
    assert_eq!(pendings(&daemon, client)[0]["pending"], json!(["beta"]));
    assert_eq!(pendings(&daemon, only_alpha)[0]["pending"], json!([]));
    let since = |daemon: &mut Daemon| {
        daemon
            .request(
                client,
                "_ai.localix/sessions/since",
                json!({ "cursor": cursor }),
            )
            .unwrap()
    };
    assert_eq!(since(&mut daemon)["pending"], json!(["beta"]));
    daemon.release(BETA);
    assert_eq!(pendings(&daemon, client).len(), 2);
    assert_eq!(pendings(&daemon, client)[1]["pending"], json!([]));
    // It follows the read's sessions: the list's cursor after its last `created`.
    let changes = daemon.changes(client);
    let ops: Vec<&Value> = changes.iter().map(|c| &c["op"]).collect();
    assert_eq!(ops, [&json!("created"), &json!("created")]);
    assert_eq!(pendings(&daemon, client)[1]["cursor"], changes[1]["cursor"]);
    assert!(since(&mut daemon).get("pending").is_none());
    daemon.list(client, json!({}));
    assert_eq!(pendings(&daemon, client).len(), 2);
    assert_eq!(pendings(&daemon, only_alpha).len(), 1);
}

#[test]
fn cwd_keeps_a_project_folder_and_the_folders_inside_it_not_a_sibling() {
    let mut daemon = Daemon::new();
    for cwd in ["/work", "/work/web", "/work-old"] {
        daemon.agent(ALPHA).new_session(cwd);
    }
    let client = daemon.client(owner());
    daemon.list(client, json!({}));
    let page = daemon.list(client, json!({ "cwd": "/work" }));
    let mut cwds: Vec<&str> = page["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["cwd"].as_str())
        .collect();
    cwds.sort_unstable();
    assert_eq!(cwds, ["/work", "/work/web"]);
}

#[test]
fn pages_are_newest_first_two_hundred_long_and_a_foreign_cursor_is_invalid_params() {
    let mut daemon = Daemon::new();
    for _ in 0..450 {
        daemon.agent(ALPHA).new_session("/work");
    }
    let client = daemon.client(owner());
    daemon.list(client, json!({}));
    let first = daemon.list(client, json!({}));
    assert_eq!(first["sessions"].as_array().map(Vec::len), Some(200));
    let all = daemon.list_all(client);
    assert_eq!(all.len(), 450);
    let moments: Vec<&str> = all.iter().filter_map(|e| e["updatedAt"].as_str()).collect();
    assert!(
        moments.windows(2).all(|pair| pair[0] >= pair[1]),
        "newest first"
    );
    let refused = daemon.request(client, "session/list", json!({ "cursor": "not-ours" }));
    assert_eq!(refused, Err(-32602));
}

#[test]
fn a_client_that_comes_back_gets_only_what_it_missed_or_is_told_to_read_again() {
    let mut daemon = Daemon::new();
    let first = daemon.client(owner());
    let kept = meta_of(&daemon.list(first, json!({})))["cursor"].clone();
    let other = daemon.client(owner());
    let made = daemon.request(
        other,
        "session/new",
        json!({ "cwd": "/work", "mcpServers": [] }),
    );
    let back = daemon.client(owner());
    let since = |daemon: &mut Daemon| {
        let cursor = json!({ "cursor": kept });
        daemon
            .request(back, "_ai.localix/sessions/since", cursor)
            .unwrap()
    };
    // A session made is in the list from its first turn: nothing to give before.
    assert_eq!(since(&mut daemon)["changes"], json!([]));
    let id = made.as_ref().map(|made| made["sessionId"].clone()).unwrap();
    prompt(&mut daemon, other, &id);
    let since = since(&mut daemon);
    let last = daemon.changes(other).last().cloned().unwrap();
    assert_eq!(since["changes"], json!([last]));
    assert_eq!(since["cursor"], last["cursor"]);
    assert!(since.get("reset").is_none());
    if let Ok(made) = made {
        assert_eq!(last["sessionId"], made["sessionId"]);
    }
    let elsewhere = daemon
        .request(
            back,
            "_ai.localix/sessions/since",
            json!({ "cursor": "AAAAAAAAAAAA:1" }),
        )
        .unwrap();
    assert_eq!(elsewhere["changes"], json!([]));
    assert_eq!(elsewhere["reset"], true);
}

/// A prompt in `session` by `conn`; the fake ends its turn at once.
fn prompt(daemon: &mut Daemon, conn: localixd_core::ConnId, session: &Value) {
    let prompt = json!({ "sessionId": session, "prompt": [{ "type": "text", "text": "hi" }] });
    assert!(daemon.request(conn, "session/prompt", prompt).is_ok());
}

#[test]
fn a_session_made_reaches_every_client_that_may_list_it_and_no_other_at_its_first_turn() {
    let mut daemon = Daemon::new();
    let owner_conn = daemon.client(owner());
    let other = daemon.client(owner());
    let limited = daemon.client(DeviceGrant {
        folders: Some(vec!["/elsewhere".to_owned()]),
        ..owner()
    });
    let made = daemon.request(
        owner_conn,
        "session/new",
        json!({ "cwd": "/work", "mcpServers": [] }),
    );
    assert!(made.is_ok(), "{made:?}");
    for conn in [owner_conn, other, limited] {
        assert_eq!(
            daemon.changes(conn),
            Vec::<Value>::new(),
            "told before a turn"
        );
    }
    prompt(&mut daemon, owner_conn, &made.unwrap()["sessionId"]);
    for conn in [owner_conn, other] {
        let changes = daemon.changes(conn);
        let ops: Vec<&Value> = changes.iter().map(|change| &change["op"]).collect();
        assert_eq!(ops, [&json!("created"), &json!("updated")], "{changes:?}");
        let meta = &changes[0]["session"]["_meta"];
        assert_eq!(
            meta["ai.localix/harness"],
            json!({ "id": "alpha", "name": "Alpha" })
        );
        assert_eq!(meta["ai.localix/turn"]["state"], "running");
        assert_eq!(
            changes[1]["session"]["_meta"]["ai.localix/turn"]["state"],
            "idle"
        );
    }
    assert_eq!(daemon.changes(limited), Vec::<Value>::new());
}
