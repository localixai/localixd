//! One session's stream, case by case: numbered updates, the limits, the book, a cursor, and a
//! replay recorded in it.

use localixd_contracts::ids::SessionId;
use localixd_contracts::stream::Cursor;
use serde_json::{Value, json};

use super::stream::Stream;
use super::streams::{Limits, STREAM_LIMITS, Streams, epoch_of};

fn note(text: &str) -> Value {
    json!({ "sessionId": "s", "update": { "sessionUpdate": "agent_message_chunk", "messageId": "m", "content": { "type": "text", "text": text } } })
}

fn text_of(json: &str) -> String {
    let note: Value = serde_json::from_str(json).unwrap();
    note["update"]["content"]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn stream(limits: Limits, born: bool) -> Stream {
    Stream::new(epoch_of(1, 2), limits, born)
}

fn cursor(stream: &Stream, seq: u64) -> Cursor {
    stream.cursor(seq).unwrap()
}

#[test]
fn numbers_each_update_from_1_and_stamps_its_cursor_and_when_it_was_seen() {
    let mut stream = stream(STREAM_LIMITS, true);
    let first = stream.push(note("a"), 1000);
    let second = stream.push(note("b"), 2000);
    assert_eq!([first.seq, second.seq], [1, 2]);
    let stamped = &second.note["_meta"];
    assert_eq!(stamped["ai.localix/cursor"], cursor(&stream, 2).to_string());
    assert_eq!(stamped["ai.localix/at"], 2000);
    assert_eq!(stream.last(), 2);
    assert_ne!(epoch_of(1, 3), *stream.epoch());
}

#[test]
fn resumes_after_a_cursor_it_holds_says_restart_or_expired_when_it_cannot() {
    use localixd_contracts::stream::GapReason::{Expired, Restart};
    let mut stream = stream(
        Limits {
            updates: 3,
            ..STREAM_LIMITS
        },
        true,
    );
    for text in ["a", "b", "c", "d", "e"] {
        stream.push(note(text), 0);
    }
    assert_eq!(stream.floor(), 3);
    assert!(!stream.whole());
    assert_eq!(stream.resume(&cursor(&stream, 2)), Ok(2));
    let after: Vec<String> = stream.after(2).map(text_of).collect();
    assert_eq!(after, ["c", "d", "e"]);
    assert_eq!(stream.resume(&cursor(&stream, 1)), Err(Expired));
    assert_eq!(stream.resume(&cursor(&stream, 6)), Err(Restart));
    let other = Cursor::new(epoch_of(9, 9), 4).unwrap();
    assert_eq!(stream.resume(&other), Err(Restart));
    assert_eq!(stream.resume(&cursor(&stream, 5)), Ok(5));
    assert_eq!(stream.after(5).count(), 0);
}

#[test]
fn keeps_within_its_bytes_however_few_updates() {
    let mut stream = stream(
        Limits {
            bytes: 4096,
            ..STREAM_LIMITS
        },
        true,
    );
    for _ in 0..10 {
        stream.push(note(&"x".repeat(1000)), 0);
    }
    assert!(stream.bytes() <= 4096);
    assert!(stream.after(0).count() > 0);
    assert_eq!(stream.last(), 10);
}

#[test]
fn every_stream_together_keeps_within_the_budget_the_largest_giving_first() {
    let mut streams = Streams::new(Limits {
        updates: 1000,
        bytes: 1 << 20,
        total_bytes: 20_000,
    });
    let (big, small, new) = (
        SessionId::new("big".into()),
        SessionId::new("small".into()),
        SessionId::new("new".into()),
    );
    streams.ensure(&big, || epoch_of(1, 1));
    streams.ensure(&small, || epoch_of(1, 2));
    for _ in 0..50 {
        streams.push(&big, note(&"y".repeat(300)), 0);
    }
    streams.push(&small, note("z"), 0);
    assert!(streams.total_bytes() <= 20_000);
    assert_eq!(streams.get(&small).unwrap().after(0).count(), 1);
    assert!(streams.get(&big).unwrap().after(0).count() < 50);
    streams.born(&new, epoch_of(2, 2));
    assert!(streams.get(&new).unwrap().whole());
    streams.drop(&new);
    streams.ensure(&new, || epoch_of(3, 3));
    assert_ne!(*streams.get(&new).unwrap().epoch(), epoch_of(2, 2));
    assert!(!streams.get(&new).unwrap().whole());
}

/// A replay of these texts recorded into the stream and kept as its book.
fn replayed(stream: &mut Stream, texts: &[&str]) -> Option<u64> {
    stream.begin_replay();
    for text in texts {
        stream.record(note(text));
    }
    stream.keep_replay()
}

#[test]
fn a_replay_kept_is_the_start_of_the_whole_history_the_updates_after_it_follow() {
    let mut stream = stream(STREAM_LIMITS, false);
    stream.push(note("a"), 0);
    assert!(!stream.whole());
    assert_eq!(replayed(&mut stream, &["h1", "a"]), Some(1));
    stream.push(note("b"), 0);
    assert!(stream.whole());
    let all: Vec<String> = stream.whole_history().into_iter().map(text_of).collect();
    assert_eq!(all, ["h1", "a", "b"]);
    let after: Vec<String> = stream.after(1).map(text_of).collect();
    assert_eq!(after, ["b"]);
    stream.forget_history();
    assert!(!stream.whole());
    assert_eq!(stream.whole_history(), Vec::<&str>::new());
}

#[test]
fn past_its_limits_the_updates_the_history_holds_go_first_then_the_history() {
    let mut stream = stream(
        Limits {
            updates: 4,
            ..STREAM_LIMITS
        },
        false,
    );
    stream.push(note("a"), 0);
    replayed(&mut stream, &["h1", "a"]);
    stream.push(note("b"), 0);
    stream.push(note("c"), 0);
    assert!(stream.whole());
    assert_eq!(stream.floor(), 2);
    stream.push(note("d"), 0);
    assert!(!stream.whole());
    let after: Vec<String> = stream.after(0).map(text_of).collect();
    assert_eq!(after, ["b", "c", "d"]);
}

#[test]
fn a_replay_past_the_limits_keeps_its_newest_part_never_whole() {
    let mut stream = stream(
        Limits {
            updates: 2,
            ..STREAM_LIMITS
        },
        false,
    );
    replayed(&mut stream, &["h1", "h2", "h3"]);
    assert!(!stream.whole());
    let book = stream.book().unwrap();
    assert_eq!(book.history.len(), 2);
    assert!(!book.history.complete());
}

#[test]
fn a_turn_folded_into_the_book_keeps_what_was_said_without_cursors() {
    let mut stream = stream(STREAM_LIMITS, true);
    stream.push(note("said"), 5);
    stream.push(
        json!({ "sessionId": "s", "update": { "sessionUpdate": "state_update", "state": "idle" } }),
        6,
    );
    stream.fold();
    let book = stream.book().unwrap();
    assert_eq!(book.at, 2);
    assert_eq!(book.history.len(), 1);
    let folded: Value = serde_json::from_str(book.history.note(0).unwrap()).unwrap();
    assert_eq!(folded["_meta"], json!({ "ai.localix/at": 5 }));
    assert_eq!(folded["update"]["_meta"]["ai.localix/place"]["turn"], "1");
    assert!(stream.whole());
}
