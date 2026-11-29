//! A harness whose list cannot be read (map LXD-002). Its first read ending in failure ends a
//! client's wait as a whole read does: the harness leaves `pending` and the client is told why
//! in `_ai.localix/sessions/pending`'s `failed`. One that cannot run (found speaking another
//! version, or that did not start) is then neither started for a read nor pending, and logs
//! nothing on each list; nor is one that has no `session/list` (a read answered `-32601`, as the
//! translator answers for a v1 harness without `sessionCapabilities.list`, D3), even once a
//! session starts it; one whose read failed otherwise is read again by the next list, never on a
//! clock (E5).

use localixd_core::{ConnId, Level};
use serde_json::{Value, json};

use crate::driver::{ALPHA, BETA, Daemon, harness};
use crate::fault::Fault;
use crate::heard::meta_of;
use crate::owner;

const PENDING: &str = "_ai.localix/sessions/pending";

/// The last `_ai.localix/sessions/pending` a client heard.
fn last_pending(daemon: &Daemon, conn: ConnId) -> Value {
    daemon
        .heard(conn, PENDING)
        .last()
        .cloned()
        .unwrap_or(Value::Null)
}

/// How many `sessions.read` lines were logged of `beta`.
fn read_logs(daemon: &Daemon) -> usize {
    let beta = Some(BETA.to_owned());
    daemon
        .logs
        .iter()
        .filter(|(event, of, _)| *event == "sessions.read" && *of == beta)
        .count()
}

/// The level of the last `sessions.read` line logged of `beta`.
fn read_level(daemon: &Daemon) -> Option<Level> {
    let beta = Some(BETA.to_owned());
    daemon
        .logs
        .iter()
        .rev()
        .find(|(event, of, _)| *event == "sessions.read" && *of == beta)
        .map(|(_, _, level)| *level)
}

fn spawned(daemon: &Daemon, id: &str) -> usize {
    daemon.spawned.get(&harness(id)).copied().unwrap_or(0)
}

/// A first list with `beta` failing as `fault`: the client's wait ends, `beta` named in `failed`
/// with `code`.
fn first_list_fails(fault: Fault, code: i32) -> (Daemon, ConnId) {
    let mut daemon = Daemon::new();
    daemon.agent(ALPHA).new_session("/work");
    daemon.faults.insert(harness(BETA), fault);
    let client = daemon.client(owner());
    let page = daemon.list(client, json!({}));
    assert_eq!(meta_of(&page)["pending"], json!(["alpha", "beta"]));
    let told = last_pending(&daemon, client);
    assert_eq!(told["pending"], json!([]), "the wait ends: {told}");
    let failed = told["failed"].as_array().cloned().unwrap_or_default();
    assert_eq!(failed.len(), 1, "beta's read is told failed: {told}");
    assert_eq!(failed[0]["harness"], json!(BETA));
    assert_eq!(failed[0]["code"], json!(code));
    assert!(failed[0]["message"].as_str().is_some_and(|m| !m.is_empty()));
    assert_eq!(read_logs(&daemon), 1, "one line for the failure");
    assert_eq!(read_level(&daemon), Some(Level::Warn), "a real failure");
    (daemon, client)
}

#[test]
fn a_harness_speaking_another_version_ends_the_wait_and_is_not_read_again() {
    let (mut daemon, client) = first_list_fails(Fault::Initialize(-32022), -32602);
    let page = daemon.list(client, json!({}));
    assert!(meta_of(&page).get("pending").is_none(), "{page}");
    assert_eq!(spawned(&daemon, BETA), 1, "never started for a read again");
    assert_eq!(read_logs(&daemon), 1, "nothing logged on each list");
}

#[test]
fn a_harness_that_did_not_start_ends_the_wait_and_is_not_started_again_by_a_list() {
    let (mut daemon, client) = first_list_fails(Fault::Initialize(-32603), -32603);
    for _ in 0..3 {
        let page = daemon.list(client, json!({}));
        assert!(meta_of(&page).get("pending").is_none(), "{page}");
    }
    assert_eq!(spawned(&daemon, BETA), 1, "never started for a read again");
    assert_eq!(read_logs(&daemon), 1, "nothing logged on each list");
}

#[test]
fn a_harness_that_did_not_start_is_read_once_a_session_starts_it() {
    let (mut daemon, client) = first_list_fails(Fault::Initialize(-32603), -32603);
    daemon.faults.clear();
    let pick = json!({ "cwd": "/work", "mcpServers": [], "_meta": { "ai.localix/harness": { "id": BETA } } });
    daemon.request(client, "session/new", pick).unwrap();
    let page = daemon.list(client, json!({}));
    assert_eq!(
        meta_of(&page)["pending"],
        json!(["beta"]),
        "read once it ran"
    );
    assert_eq!(daemon.lists_asked.get(&harness(BETA)), Some(&1));
    let told = last_pending(&daemon, client);
    assert_eq!(told["pending"], json!([]));
    assert!(told.get("failed").is_none(), "read whole: {told}");
}

#[test]
fn a_read_answered_with_an_error_ends_the_wait_and_the_next_list_reads_again() {
    let (mut daemon, client) = first_list_fails(Fault::List(-32000, "sessions unreadable"), -32000);
    let told = last_pending(&daemon, client);
    assert_eq!(told["failed"][0]["message"], json!("sessions unreadable"));
    daemon.faults.clear();
    let page = daemon.list(client, json!({}));
    assert_eq!(
        meta_of(&page)["pending"],
        json!(["beta"]),
        "asked again by the list"
    );
    let told = last_pending(&daemon, client);
    assert_eq!(told["pending"], json!([]));
    assert!(told.get("failed").is_none(), "read whole this time: {told}");
    assert_eq!(read_logs(&daemon), 1);
}

#[test]
fn a_harness_with_no_session_list_ends_the_wait_and_is_not_read_again() {
    let (mut daemon, client) = first_list_fails(Fault::List(-32601, "Method not found"), -32601);
    let pick = json!({ "cwd": "/work", "mcpServers": [], "_meta": { "ai.localix/harness": { "id": BETA } } });
    daemon.request(client, "session/new", pick).unwrap();
    for _ in 0..3 {
        let page = daemon.list(client, json!({}));
        assert!(meta_of(&page).get("pending").is_none(), "{page}");
    }
    assert_eq!(read_logs(&daemon), 1, "nothing logged on each list");
}

#[test]
fn a_page_that_is_not_a_session_list_ends_the_wait() {
    first_list_fails(Fault::Page, -32603);
}

#[test]
fn a_read_under_way_when_the_daemon_ends_ends_the_wait_and_says_why() {
    let mut daemon = Daemon::new();
    daemon.hold(BETA);
    let client = daemon.client(owner());
    let page = daemon.list(client, json!({}));
    assert_eq!(meta_of(&page)["pending"], json!(["alpha", "beta"]));
    daemon.feed(localixd_core::Input::Shutdown);
    let told = last_pending(&daemon, client);
    assert_eq!(told["pending"], json!([]), "{told}");
    assert_eq!(told["failed"][0]["code"], json!(-32603));
    assert_eq!(
        told["failed"][0]["message"],
        json!("Internal error: the harness is gone")
    );
    assert_eq!(read_logs(&daemon), 1);
    assert_eq!(
        read_level(&daemon),
        Some(Level::Debug),
        "a read the daemon's own stop cut is no failure to warn of"
    );
}
