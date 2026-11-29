//! A stream while its harness replays the session: the replay kept aside, then taken as the
//! book or dropped, and history the replay extends.

use serde_json::Value;

use super::Stream;
use crate::sessions::book::History;
use crate::sessions::kinds::Kind;

impl Stream {
    /// A replay begins: its updates are placed from the stream's own sequence and recorded.
    pub(crate) fn begin_replay(&mut self) {
        self.replay = Some(History::default());
    }

    /// Records an update of the replay under way, placed; answers it as its peer is sent it.
    pub(crate) fn record(&mut self, mut note: Value) -> Value {
        let Some(replay) = self.replay.as_mut() else {
            return note;
        };
        replay.places.place(&mut self.ids, &mut note);
        let person = Kind::of(&note["update"]).by_person();
        replay.append(note.to_string().into(), person);
        replay.bound(self.limits.updates, self.limits.bytes);
        note
    }

    /// The replay under way ends: kept as the book, in place of any before; answers the book's
    /// number, or none when there was no replay or it could not be kept.
    pub(crate) fn keep_replay(&mut self) -> Option<u64> {
        let replay = self.replay.take()?;
        self.forget_history();
        self.live = replay.places.clone();
        if replay.len() > self.limits.updates || replay.bytes() > self.limits.bytes {
            return None;
        }
        self.bytes += replay.bytes();
        let kept = self.booked(replay, self.last());
        let number = kept.number;
        self.kept = Some(kept);
        self.bound();
        self.kept.as_ref().map(|_| number)
    }

    /// A replay given up on: nothing of it is kept.
    pub(crate) fn drop_replay(&mut self) {
        self.replay = None;
    }

    /// History the harness sent after its replay's end: placed as the live updates are, and
    /// kept at the end of the book while the stream is whole.
    pub(crate) fn extend_history(&mut self, mut note: Value) -> Value {
        self.live.place(&mut self.ids, &mut note);
        if self.whole() {
            let person = Kind::of(&note["update"]).by_person();
            self.append(note.to_string().into(), person);
            self.bound();
        }
        note
    }
}
