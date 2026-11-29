//! Held sessions and the agent's files: an idle session reopened while its file is as the daemon
//! last knew it is served from the book with nothing asked of the harness; a file changed outside
//! (said by the watch, or found at use) drops the book, closes the session in its harness and
//! replays it.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a broken expectation is the test's failure"
)]

#[path = "sessions/rig.rs"]
#[allow(
    dead_code,
    reason = "shared by two test targets, each using part of it"
)]
mod rig;
#[path = "sessions/seen.rs"]
#[allow(
    dead_code,
    reason = "shared by two test targets, each using part of it"
)]
mod seen;
#[path = "sessions/updates.rs"]
#[allow(
    dead_code,
    reason = "shared by two test targets, each using part of it"
)]
mod updates;

use localixd_contracts::ids::HarnessId;
use localixd_core::sessions::OWN_WRITES_MS;
use localixd_core::{ConnId, Input, Print, WatchEvent};
use rig::Rig;
use serde_json::json;
use updates::{person, said, state, text};

const DIR: &str = "/sessions";
const NAME: &str = "work/h-1.jsonl";
const FILE: &str = "/sessions/work/h-1.jsonl";

fn print(size: u64) -> Print {
    Print {
        dev: 1,
        ino: 7,
        size,
        tail: [u8::try_from(size % 256).unwrap(); 32],
    }
}

/// The watch of the harness's folder says `names` changed (`None`: it cannot say what).
fn heard(rig: &mut Rig, names: Option<&[&str]>) {
    let names = names.map(|names| names.iter().map(|name| (*name).to_owned()).collect());
    rig.feed(Input::Watch(WatchEvent::Names {
        harness: HarnessId::try_from("fake".to_owned()).unwrap(),
        names,
    }));
}

/// A session made and given one turn, its file written by the harness meanwhile (the daemon's
/// own change, noted), then left by its client and held; the clock past `OWN_WRITES_MS`.
fn held() -> (Rig, String) {
    let mut rig = Rig::following(Some(DIR));
    let one = rig.client();
    let id = rig.new_session(one, "h-1");
    rig.update("h-1", &person("u1", "hello"));
    rig.update("h-1", &state("running"));
    rig.update("h-1", &said("a1", "hi there"));
    rig.prints.insert(FILE.to_owned(), print(100));
    heard(&mut rig, Some(&[NAME]));
    rig.update("h-1", &state("idle"));
    let close = rig.request(one, "session/close", json!({ "sessionId": id }));
    assert!(Rig::answer_to(&rig.drain(one), close).is_ok());
    assert!(
        !rig.was_asked("session/close"),
        "a followed session is held open"
    );
    rig.tick(OWN_WRITES_MS + 1_000);
    assert_eq!(rig.printed, [FILE], "the daemon's own change is noted");
    (rig, id)
}

/// A second client opens the session with its whole history: the texts it is sent.
fn reopen(rig: &mut Rig, id: &str) -> (ConnId, Vec<String>) {
    let two = rig.client();
    let params = json!({ "sessionId": id, "cwd": rig::CWD, "mcpServers": [], "replayFrom": { "type": "start" } });
    rig.request(two, "session/resume", params);
    let texts = Rig::updates(&rig.drain(two)).iter().map(text).collect();
    (two, texts)
}

#[test]
fn an_idle_reopen_of_an_unchanged_file_is_served_from_the_book_with_nothing_asked_of_the_harness() {
    let (mut rig, id) = held();
    let (_, texts) = reopen(&mut rig, &id);
    assert!(
        rig.asked.is_empty(),
        "the harness was asked {:?}",
        rig.asked
    );
    assert_eq!(
        rig.printed,
        [FILE, FILE],
        "the file is printed again at use"
    );
    assert!(texts.iter().any(|text| text == "hi there"), "{texts:?}");
}

#[test]
fn a_change_the_watch_cannot_name_keeps_the_book_while_the_file_prints_the_same() {
    let (mut rig, id) = held();
    heard(&mut rig, None);
    assert!(!rig.was_asked("session/close"));
    let (_, texts) = reopen(&mut rig, &id);
    assert!(
        rig.asked.is_empty(),
        "the harness was asked {:?}",
        rig.asked
    );
    assert!(texts.iter().any(|text| text == "hi there"), "{texts:?}");
}

#[test]
fn a_file_changed_outside_closes_the_held_session_and_its_next_opening_replays() {
    let (mut rig, id) = held();
    rig.prints.insert(FILE.to_owned(), print(180));
    heard(&mut rig, Some(&[NAME]));
    let closed = rig.take("session/close");
    assert_eq!(closed.params, json!({ "sessionId": "h-1" }));
    reopen(&mut rig, &id);
    let resumed = rig.take("session/resume");
    assert_eq!(resumed.params["replayFrom"], json!({ "type": "start" }));
}

#[test]
fn a_file_found_changed_at_use_drops_the_book_closes_the_session_and_replays_it() {
    let (mut rig, id) = held();
    // Written outside with no word from the watch (a dropped event).
    rig.prints.insert(FILE.to_owned(), print(240));
    let (two, texts) = reopen(&mut rig, &id);
    assert!(
        texts.is_empty(),
        "nothing is served from the book: {texts:?}"
    );
    let methods: Vec<&str> = rig.asked.iter().map(|asked| asked.method).collect();
    assert_eq!(methods, ["session/close", "session/resume"]);
    let resumed = rig.take("session/resume");
    assert_eq!(resumed.params["replayFrom"], json!({ "type": "start" }));
    rig.update("h-1", &person("u1", "hello"));
    rig.update("h-1", &said("a1", "hi from the file"));
    rig.update("h-1", &json!({ "sessionUpdate": "replay_complete" }));
    rig.answer(&resumed, json!({ "configOptions": [] }));
    let replayed: Vec<String> = Rig::updates(&rig.drain(two)).iter().map(text).collect();
    assert_eq!(replayed, ["hello", "hi from the file", ""]);
}

#[test]
fn a_harness_whose_folder_is_not_known_replays_every_idle_reopen() {
    let mut rig = Rig::new();
    let one = rig.client();
    let id = rig.new_session(one, "h-1");
    let close = rig.request(one, "session/close", json!({ "sessionId": id }));
    let closing = rig.take("session/close");
    rig.answer(&closing, json!({}));
    assert!(Rig::answer_to(&rig.drain(one), close).is_ok());
    reopen(&mut rig, &id);
    assert!(rig.was_asked("session/resume"));
    assert_eq!(rig.printed, Vec::<String>::new());
}
