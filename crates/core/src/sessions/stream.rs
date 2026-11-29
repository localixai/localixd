//! One session's stream: its updates as the daemon sends them, numbered `<epoch>:<seq>` from 1, the
//! most recent kept ([`Limits`]), and the book before them (`book.rs`) when it is known. It lives
//! as long as the daemon runs; it is made anew, with a new epoch, only when the session was
//! forgotten. Everything in it is derived from the harness and may be dropped at any time: what is
//! missing is asked of the harness again, never pieced together.

use std::collections::VecDeque;

use localixd_contracts::meta::MetaKey;
use localixd_contracts::stream::{Cursor, Epoch, GapReason};
use serde_json::Value;

use super::book::History;
use super::kinds::Kind;
use super::places::{PlaceIds, PlaceState};
use super::streams::Limits;

/// One kept update: its number, its kind and its JSON as sent.
#[derive(Debug, Clone)]
struct Entry {
    seq: u64,
    kind: Kind,
    json: Box<str>,
}

/// The book a stream keeps, up to update `at` of the stream; `number` tells one kept history
/// from the next, so a mark into an older one is known to be stale.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    pub(crate) history: History,
    pub(crate) at: u64,
    pub(crate) number: u64,
}

/// An update numbered and stamped, ready for every watcher.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Numbered {
    pub(crate) note: Value,
    pub(crate) seq: u64,
}

/// One session's stream.
#[derive(Debug, Clone)]
pub(crate) struct Stream {
    epoch: Epoch,
    limits: Limits,
    entries: VecDeque<Entry>,
    next: u64,
    bytes: usize,
    kept: Option<Kept>,
    books: u64,
    ids: PlaceIds,
    live: PlaceState,
    /// A replay under way, recorded to become the book at its end.
    replay: Option<History>,
}

mod replaying;

impl Stream {
    /// A stream of `epoch`; `born` for a session made just now, whose whole history it holds.
    pub(crate) fn new(epoch: Epoch, limits: Limits, born: bool) -> Self {
        let mut stream = Self {
            epoch,
            limits,
            entries: VecDeque::new(),
            next: 1,
            bytes: 0,
            kept: None,
            books: 0,
            ids: PlaceIds::default(),
            live: PlaceState::default(),
            replay: None,
        };
        if born {
            stream.kept = Some(stream.booked(History::default(), 0));
        }
        stream
    }

    fn booked(&mut self, history: History, at: u64) -> Kept {
        self.books += 1;
        Kept {
            history,
            at,
            number: self.books,
        }
    }

    pub(crate) const fn epoch(&self) -> &Epoch {
        &self.epoch
    }

    pub(crate) const fn bytes(&self) -> usize {
        self.bytes
    }

    /// The book, read only: what a tail and its pages are cut from.
    pub(crate) const fn book(&self) -> Option<&Kept> {
        self.kept.as_ref()
    }

    /// The number of the last update; 0 before any.
    pub(crate) const fn last(&self) -> u64 {
        self.next - 1
    }

    /// The number of the oldest update kept; `last + 1` when none is.
    pub(crate) fn floor(&self) -> u64 {
        self.entries.front().map_or(self.next, |entry| entry.seq)
    }

    /// It holds the session's whole history: the harness's last replay (or nothing, for a
    /// session made here) and every update since, none dropped.
    pub(crate) fn whole(&self) -> bool {
        self.kept
            .as_ref()
            .is_some_and(|kept| kept.history.complete() && self.floor() <= kept.at + 1)
    }

    /// The cursor at `seq`.
    pub(crate) fn cursor(&self, seq: u64) -> Option<Cursor> {
        Cursor::new(self.epoch.clone(), seq)
    }

    /// Numbers an update (a `session/update`'s params), stamps its place, cursor and when it was
    /// first seen (`at`, milliseconds since the Unix epoch), and keeps it.
    pub(crate) fn push(&mut self, mut note: Value, at: u64) -> Numbered {
        let seq = self.next;
        self.next += 1;
        self.live.place(&mut self.ids, &mut note);
        if let Some(fields) = note.as_object_mut() {
            let meta = fields
                .entry("_meta")
                .or_insert_with(|| Value::Object(serde_json::Map::new()));
            if let (Some(meta), Some(cursor)) = (meta.as_object_mut(), self.cursor(seq)) {
                meta.insert(
                    MetaKey::Cursor.as_str().to_owned(),
                    cursor.to_string().into(),
                );
                meta.insert(MetaKey::At.as_str().to_owned(), at.into());
            }
        }
        let kind = Kind::of(&note["update"]);
        let json: Box<str> = note.to_string().into();
        self.bytes += json.len();
        self.entries.push_back(Entry { seq, kind, json });
        self.bound();
        Numbered { note, seq }
    }

    /// Takes the updates after the book into it, without their cursors, as a replay would give
    /// them now (what was said and done, not the turn's states): run when a turn ends, so a tail
    /// and its pages are cut from one history. The updates stay for cursors; being covered, they
    /// are the first given up past the limits.
    pub(crate) fn fold(&mut self) {
        let Some(at) = self.kept.as_ref().map(|kept| kept.at) else {
            return;
        };
        if !self.whole() {
            return;
        }
        let folded: Vec<(Box<str>, bool)> = self
            .entries
            .iter()
            .filter(|entry| entry.seq > at && entry.kind.of_history())
            .filter_map(|entry| uncursored(&entry.json).map(|json| (json, entry.kind)))
            .map(|(json, kind)| (json, kind.by_person()))
            .collect();
        for (json, person) in folded {
            self.append(json, person);
        }
        let last = self.last();
        if let Some(kept) = self.kept.as_mut() {
            kept.at = last;
        }
        self.bound();
    }

    fn append(&mut self, json: Box<str>, person: bool) {
        if let Some(kept) = self.kept.as_mut() {
            self.bytes += json.len();
            kept.history.append(json, person);
        }
    }

    /// The book is no longer known to be the harness's (the session opened anew there).
    pub(crate) fn forget_history(&mut self) {
        if let Some(kept) = self.kept.take() {
            self.bytes -= kept.history.bytes();
        }
    }

    fn bound(&mut self) {
        while self.over() && self.shed().is_some() {}
    }

    fn over(&self) -> bool {
        let notes = self.kept.as_ref().map_or(0, |kept| kept.history.len());
        self.entries.len() + notes > self.limits.updates || self.bytes > self.limits.bytes
    }

    /// Gives up what matters least; its bytes, none when nothing is left. An update the book
    /// already covers goes first; once only updates after it are left, the book goes (dropping
    /// one of them would leave it incomplete anyway), then the oldest update.
    pub(crate) fn shed(&mut self) -> Option<usize> {
        if let Some(at) = self.kept.as_ref().map(|kept| kept.at)
            && (self.entries.is_empty() || self.floor() > at)
        {
            let bytes = self.kept.as_ref().map_or(0, |kept| kept.history.bytes());
            self.forget_history();
            return Some(bytes);
        }
        let entry = self.entries.pop_front()?;
        self.bytes -= entry.json.len();
        Some(entry.json.len())
    }

    /// Where a client at `cursor` resumes: after its `seq` when every update since is kept, else
    /// why it cannot (another epoch or a place never reached: `restart`; older than kept:
    /// `expired`).
    pub(crate) fn resume(&self, cursor: &Cursor) -> Result<u64, GapReason> {
        if *cursor.epoch() != self.epoch || cursor.seq() > self.last() {
            return Err(GapReason::Restart);
        }
        if cursor.seq() + 1 < self.floor() {
            return Err(GapReason::Expired);
        }
        Ok(cursor.seq())
    }

    /// The updates kept after `seq`, oldest first, as JSON.
    pub(crate) fn after(&self, seq: u64) -> impl Iterator<Item = &str> {
        let start = self.entries.partition_point(|entry| entry.seq <= seq);
        self.entries.range(start..).map(|entry| entry.json.as_ref())
    }

    /// The whole history when the stream holds it: the book, then every update since.
    pub(crate) fn whole_history(&self) -> Vec<&str> {
        let Some(kept) = self.kept.as_ref().filter(|_| self.whole()) else {
            return Vec::new();
        };
        let book = kept.history.notes(0, kept.history.len());
        book.chain(self.after(kept.at)).collect()
    }
}

/// An update's JSON without its notification's cursor (it keeps when it was first seen).
fn uncursored(json: &str) -> Option<Box<str>> {
    let mut note: Value = serde_json::from_str(json).ok()?;
    if let Some(meta) = note.get_mut("_meta").and_then(Value::as_object_mut) {
        meta.shift_remove(MetaKey::Cursor.as_str());
    }
    Some(note.to_string().into())
}
