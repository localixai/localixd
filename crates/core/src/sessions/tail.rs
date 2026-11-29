//! Latest turns first: a session opened with `_ai.localix/tail` is sent the newest part of its
//! book, and reads older parts a page at a time (`_ai.localix/session/history`), so a long history
//! never crosses the link at once. Pages are cut from the stream's book; a mark names the book it
//! was cut from, so a mark into a history replaced or dropped since is answered `expired`. Pages
//! are read from memory, never from the harness.

use localixd_contracts::stream::{Epoch, HistoryMark};
use serde_json::{Value, json};

use super::book::{Bounds, History};
use super::stream::Stream;

/// `ai.localix/history` for a client given `history` from note `start` on: where older history
/// is read (`older`, when the stream keeps it as `book`), and whether all of it can be read.
pub(crate) fn older_of(epoch: &Epoch, history: &History, start: usize, book: Option<u64>) -> Value {
    let older = book
        .filter(|_| start > 0)
        .and_then(|book| HistoryMark::new(epoch.clone(), book, u64::try_from(start).ok()?));
    let complete = history.complete() && (start == 0 || older.is_some());
    match older {
        Some(mark) => json!({ "older": mark.to_string(), "complete": complete }),
        None => json!({ "complete": complete }),
    }
}

/// `_ai.localix/session/history`'s answer: the page of the book before `before`, oldest first,
/// each update as the replay had it (no cursor); `expired` when the mark is not into the book
/// the stream keeps now.
pub(crate) fn page(stream: Option<&Stream>, before: &HistoryMark, bounds: Bounds) -> Value {
    let kept = stream.and_then(|stream| Some((stream, stream.book()?)));
    let valid = kept.filter(|(stream, kept)| {
        before.epoch() == stream.epoch()
            && before.book() == kept.number
            && usize::try_from(before.index()).is_ok_and(|index| index <= kept.history.len())
    });
    let Some((stream, kept)) = valid else {
        return json!({ "complete": false, "updates": [], "expired": true });
    };
    let end = usize::try_from(before.index()).unwrap_or(0);
    let start = kept.history.start_before(end, bounds);
    let updates: Vec<Value> = kept
        .history
        .notes(start, end)
        .filter_map(|json| serde_json::from_str::<Value>(json).ok())
        .map(|mut note| note["update"].take())
        .collect();
    let older = older_of(stream.epoch(), &kept.history, start, Some(kept.number));
    let mut answer = older.as_object().cloned().unwrap_or_default();
    answer.insert("updates".to_owned(), Value::Array(updates));
    Value::Object(answer)
}

impl super::Sessions {
    /// `_ai.localix/session/history`: a page of the book, from memory.
    pub(super) fn history(
        &self,
        world: &mut crate::World,
        from: crate::machine::Caller,
        request: &localixd_contracts::ext::sessions::SessionHistoryParams,
    ) {
        let page = page(
            self.streams.get(&request.session_id),
            &request.before,
            Bounds::of(request.bounds),
        );
        world.answer(from.conn, from.req, Ok(page));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::streams::STREAM_LIMITS;
    use crate::sessions::streams::epoch_of;

    fn update(tag: &str, n: usize) -> Value {
        json!({ "sessionId": "s", "update": { "sessionUpdate": tag, "messageId": format!("m{n}"), "content": { "type": "text", "text": "x" } } })
    }

    fn turns(count: usize) -> Stream {
        let mut stream = Stream::new(epoch_of(4, 4), STREAM_LIMITS, false);
        stream.begin_replay();
        for n in 0..count {
            stream.record(update("user_message_chunk", n));
            stream.record(update("agent_message_chunk", n));
        }
        stream.keep_replay();
        stream
    }

    fn one_turn() -> Bounds {
        Bounds {
            turns: 1,
            bytes: 1 << 20,
        }
    }

    #[test]
    fn a_page_before_a_mark_moves_back_a_turn_at_a_time_to_the_start() {
        let stream = turns(3);
        let book = stream.book().unwrap();
        let start = book.history.start_before(book.history.len(), one_turn());
        assert_eq!(start, 4);
        let meta = older_of(stream.epoch(), &book.history, start, Some(book.number));
        let mark: HistoryMark = serde_json::from_value(meta["older"].clone()).unwrap();
        let first = page(Some(&stream), &mark, one_turn());
        assert_eq!(first["updates"].as_array().unwrap().len(), 2);
        assert_eq!(first["complete"], true);
        let next: HistoryMark = serde_json::from_value(first["older"].clone()).unwrap();
        let last = page(Some(&stream), &next, one_turn());
        assert_eq!(
            last,
            json!({ "updates": last["updates"].clone(), "complete": true })
        );
        assert_eq!(last["updates"][0]["sessionUpdate"], "user_message_chunk");
    }

    #[test]
    fn a_mark_into_another_book_or_epoch_or_past_the_end_is_expired() {
        let stream = turns(1);
        let expired = json!({ "complete": false, "updates": [], "expired": true });
        let other_book = HistoryMark::new(stream.epoch().clone(), 2, 0).unwrap();
        assert_eq!(page(Some(&stream), &other_book, one_turn()), expired);
        let other_epoch = HistoryMark::new(epoch_of(5, 5), 1, 0).unwrap();
        assert_eq!(page(Some(&stream), &other_epoch, one_turn()), expired);
        let past = HistoryMark::new(stream.epoch().clone(), 1, 3).unwrap();
        assert_eq!(page(Some(&stream), &past, one_turn()), expired);
        assert_eq!(page(None, &past, one_turn()), expired);
    }
}
