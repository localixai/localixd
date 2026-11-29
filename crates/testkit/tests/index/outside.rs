//! Writes made outside the daemon, heard from the harness's sessions folder: the session written is
//! read again and told alone, a new write moves the quiet moment, and sessions made or deleted
//! outside are told so.

#![allow(
    clippy::unwrap_used,
    reason = "test code: a broken fixture is the test's failure"
)]

use localixd_core::index::OUTSIDE_QUIET_MS;
use serde_json::json;

use crate::driver::{ALPHA, Daemon, harness};
use crate::heard::turn_of;
use crate::{ids, owner};

/// Six sessions of `alpha` read, a client listening, its changes so far forgotten.
fn following() -> (Daemon, localixd_core::ConnId) {
    let mut daemon = Daemon::new();
    for _ in 0..6 {
        daemon.agent(ALPHA).new_session("/work");
    }
    let client = daemon.client(owner());
    assert!(
        daemon.followed.contains(&harness(ALPHA)),
        "followed from the first connection"
    );
    daemon.list(client, json!({}));
    (daemon, client)
}

#[test]
fn a_session_written_outside_is_read_again_and_only_it_is_told() {
    let (mut daemon, client) = following();
    let before = daemon.changes(client).len();
    let asked = daemon.lists_asked[&harness(ALPHA)];
    // The oldest session is continued in the harness's own command line.
    daemon.agent(ALPHA).continued("h-0001", "From the terminal");
    daemon.say(&["h-0001.jsonl".to_owned()]);
    let changes = daemon.changes(client)[before..].to_vec();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["op"], "updated");
    assert_eq!(changes[0]["session"]["title"], "From the terminal");
    assert_eq!(turn_of(&changes[0]["session"]), "running");
    // It is now the newest: one page was read to find it.
    assert_eq!(daemon.lists_asked[&harness(ALPHA)], asked + 1);
    // Quiet: the outside turn is over, told without asking the harness.
    daemon.tick(OUTSIDE_QUIET_MS - 1);
    assert_eq!(
        daemon.changes(client).len(),
        before + 1,
        "not before the quiet"
    );
    daemon.tick(1);
    let changes = daemon.changes(client)[before..].to_vec();
    assert_eq!(changes.len(), 2);
    assert_eq!(turn_of(&changes[1]["session"]), "idle");
    assert_eq!(changes[1]["sessionId"], changes[0]["sessionId"]);
    assert_eq!(daemon.lists_asked[&harness(ALPHA)], asked + 1);
}

#[test]
fn a_new_outside_write_moves_the_quiet_moment() {
    let (mut daemon, client) = following();
    let before = daemon.changes(client).len();
    daemon.agent(ALPHA).continued("h-0001", "one");
    daemon.say(&["h-0001.jsonl".to_owned()]);
    daemon.tick(2_000);
    daemon.agent(ALPHA).continued("h-0001", "two");
    daemon.say(&["h-0001.jsonl".to_owned()]);
    daemon.tick(2_000);
    let states: Vec<String> = daemon.changes(client)[before..]
        .iter()
        .map(|change| turn_of(&change["session"]).to_owned())
        .collect();
    assert_eq!(
        states,
        ["running", "running"],
        "still running 2 s after the latest write"
    );
    daemon.tick(1_000);
    assert_eq!(
        turn_of(&daemon.changes(client).last().unwrap()["session"]),
        "idle"
    );
}

#[test]
fn a_session_made_and_one_deleted_outside_are_told_as_made_and_deleted() {
    let (mut daemon, client) = following();
    let before = daemon.changes(client).len();
    let made = daemon.agent(ALPHA).new_session("/work");
    daemon.say(&[format!("{made}.jsonl")]);
    let changes = daemon.changes(client)[before..].to_vec();
    assert_eq!(changes[0]["op"], "created");
    assert_eq!(changes[0]["session"]["cwd"], "/work");
    assert_eq!(turn_of(&changes[0]["session"]), "running");
    let gone = daemon.id_of(ALPHA, "h-0002").unwrap();
    daemon.agent(ALPHA).deleted("h-0002");
    daemon.say(&["h-0002.jsonl".to_owned()]);
    let last = daemon.changes(client).last().cloned().unwrap();
    assert_eq!(last["op"], "deleted");
    assert_eq!(last["sessionId"], gone.as_str());
    assert!(last.get("session").is_none());
    let listed = ids(&daemon.list_all(client));
    assert!(!listed.contains(&gone.as_str().to_owned()));
}
