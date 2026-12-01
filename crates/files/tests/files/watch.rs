//! The watches' machine with the machine's watches stood in for. A root's files: one watch per
//! root however many listen, gone with the last; armed again after a failure, with "read again"
//! when it fails and when it is back; a flood of events said as "read again", the paths not
//! kept; past the most roots, the least recently used dropped and its listeners told. A harness
//! folder's names: kept as they came, each once, after a quiet moment; names that keep coming
//! said a second after the first; an event that names nothing (the system dropped events) said
//! as null; more names than the most said as null; a watch that fails says null at once, and
//! null again when it is back; a stopped watch says nothing more. The cases on a real watch are
//! `crates/fs/tests/fs/watch.rs`.

use localixd_contracts::ext::files::FilesChanged;
use localixd_files::watch::{MOST_EVENTS, MOST_MS, MOST_NAMES, QUIET_MS, REARM_MS};

use super::drive::Drive;

fn change(dirs: Option<&[&str]>, git: bool) -> FilesChanged {
    FilesChanged {
        root: "/root".to_owned(),
        dirs: dirs.map(|dirs| dirs.iter().map(|&dir| dir.to_owned()).collect()),
        git,
        dropped: None,
    }
}

#[test]
fn one_watch_per_root_however_many_listen_gone_with_the_last() {
    let mut drive = Drive::new(48);
    drive.watch("/root", 1);
    drive.watch("/root", 2);
    assert_eq!((drive.watches.roots(), drive.opened), (1, 1));
    drive.unwatch("/root", 2);
    assert_eq!(drive.watches.roots(), 1);
    drive.unwatch("/root", 1);
    assert_eq!(drive.watches.roots(), 0);
    assert!(
        drive.up.is_empty(),
        "the machine watch is closed with the last listener"
    );
}

#[test]
fn armed_again_after_a_failure_with_read_again_when_it_fails_and_when_it_is_back() {
    let mut drive = Drive::new(48);
    drive.watch("/root", 1);
    drive.refuse = true;
    drive.fail("/root");
    assert_eq!(drive.heard_by(1), [change(None, true)]);
    drive.pass(REARM_MS);
    // Refused again: nothing more is said (nothing was seen since the failure was said; a folder
    // that does not exist yet would read the machine again at every attempt), and it is armed
    // for twice as long.
    assert_eq!(drive.heard_by(1).len(), 1);
    drive.pass(2 * REARM_MS);
    assert_eq!(drive.heard_by(1).len(), 1);
    drive.refuse = false;
    drive.pass(4 * REARM_MS - 1);
    assert_eq!(drive.opened, 1);
    drive.pass(1);
    assert_eq!(drive.opened, 2);
    // Back: "read again", for what changed while it was down.
    assert_eq!(drive.heard_by(1).len(), 2);
}

#[test]
fn a_flood_of_events_is_said_as_read_again_the_paths_not_kept() {
    let mut drive = Drive::new(48);
    drive.watch("/root", 1);
    for _ in 0..=MOST_EVENTS {
        drive.seen("/root", Some("src/a.rs"));
    }
    drive.pass(QUIET_MS);
    assert_eq!(drive.heard_by(1), [change(None, true)]);
    drive.seen("/root", Some("src/b.rs"));
    drive.pass(QUIET_MS);
    assert_eq!(drive.heard_by(1)[1], change(Some(&["src"]), false));
}

#[test]
fn past_the_most_roots_the_least_recently_used_is_dropped_and_its_listeners_told() {
    let mut drive = Drive::new(2);
    drive.watch("/a", 1);
    drive.watch("/b", 2);
    drive.watch("/a", 3);
    drive.watch("/c", 4);
    let told: Vec<u32> = drive
        .heard
        .iter()
        .filter(|(_, _, change)| change.dropped == Some(true))
        .map(|&(_, listener, _)| listener)
        .collect();
    assert_eq!(told, [2]);
    assert_eq!(drive.watches.roots(), 2);
}

#[test]
fn a_burst_is_said_as_the_folders_it_touched_git_as_a_flag_installs_not_at_all() {
    let mut drive = Drive::new(48);
    drive.watch("/root", 1);
    for path in [
        "src/deep/a.rs",
        "README.md",
        "src/deep/b.rs",
        ".git/HEAD",
        ".git/objects/ab/cd",
        "node_modules/pkg/lib/index.js",
        "node_modules/pkg",
        ".hg/store/data",
    ] {
        drive.seen("/root", Some(path));
    }
    drive.pass(QUIET_MS);
    assert_eq!(
        drive.heard_by(1),
        [change(Some(&["", "node_modules", "src/deep"]), true)]
    );
}

#[test]
fn a_watch_refused_at_once_says_read_again_to_its_listener() {
    // The listener is added before the watch is first opened, so this "read again" reaches it:
    // the safe side of that order.
    let mut drive = Drive::new(48);
    drive.refuse = true;
    drive.watch("/root", 1);
    assert_eq!(drive.heard_by(1), [change(None, true)]);
}

#[test]
fn names_are_kept_as_they_came_each_once_after_a_quiet_moment() {
    let mut drive = Drive::new(48);
    let key = drive.watch_names("/root");
    for name in ["p/a.jsonl", "p/b.jsonl", "p/a.jsonl"] {
        drive.seen("/root", Some(name));
    }
    drive.pass(QUIET_MS - 1);
    assert_eq!(drive.told(), Vec::<Option<Vec<String>>>::new());
    drive.pass(1);
    assert_eq!(
        drive.told(),
        [Some(vec!["p/a.jsonl".into(), "p/b.jsonl".into()])]
    );
    drive.unwatch_names(key);
}

#[test]
fn names_that_keep_coming_are_said_a_second_after_the_first() {
    let mut drive = Drive::new(48);
    drive.watch_names("/root");
    for t in (0..MOST_MS + 500).step_by(50) {
        drive.seen("/root", Some(&format!("p/{t}.jsonl")));
        drive.pass(50);
    }
    let told = drive.told();
    assert_eq!(told.len(), 1);
    let first = told[0].clone().unwrap();
    assert!(first.contains(&"p/0.jsonl".to_owned()));
    assert!(!first.contains(&format!("p/{MOST_MS}.jsonl")));
    drive.pass(QUIET_MS);
    assert_eq!(drive.told().len(), 2);
}

#[test]
fn an_event_that_names_nothing_is_said_as_null() {
    let mut drive = Drive::new(48);
    drive.watch_names("/root");
    drive.seen("/root", Some("p/a.jsonl"));
    drive.seen("/root", None);
    drive.seen("/root", Some("p/b.jsonl"));
    drive.pass(QUIET_MS);
    assert_eq!(drive.told(), [None]);
    drive.seen("/root", Some("p/c.jsonl"));
    drive.pass(QUIET_MS);
    assert_eq!(drive.told()[1], Some(vec!["p/c.jsonl".to_owned()]));
}

#[test]
fn more_names_than_the_most_is_said_as_null() {
    let mut drive = Drive::new(48);
    drive.watch_names("/root");
    for n in 0..=MOST_NAMES {
        drive.seen("/root", Some(&format!("p/{n}.jsonl")));
    }
    drive.pass(QUIET_MS);
    assert_eq!(drive.told(), [None]);
}

#[test]
fn a_names_watch_that_fails_says_null_at_once_and_null_again_when_it_is_back() {
    let mut drive = Drive::new(48);
    drive.watch_names("/root");
    drive.seen("/root", Some("p/a.jsonl"));
    drive.fail("/root");
    assert_eq!(drive.told(), [None]);
    drive.pass(QUIET_MS);
    assert_eq!(drive.told(), [None]);
    drive.pass(REARM_MS);
    assert_eq!(drive.told(), [None, None]);
}

#[test]
fn a_stopped_names_watch_says_nothing_more() {
    let mut drive = Drive::new(48);
    let key = drive.watch_names("/root");
    drive.seen("/root", Some("p/a.jsonl"));
    drive.unwatch_names(key);
    drive.pass(MOST_MS);
    assert_eq!(drive.told(), Vec::<Option<Vec<String>>>::new());
    assert!(drive.up.is_empty());
}
