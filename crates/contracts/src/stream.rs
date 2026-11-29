//! A session's stream of updates as the daemon numbers it, so
//! a client that comes back resumes where it was instead of taking the whole history again.
//!
//! Every `session/update` the daemon sends a watcher carries its place under `ai.localix/cursor`:
//! `<epoch>:<seq>`. The epoch is random, one per run of the session's stream; `seq` counts that
//! stream's updates from 1, and 0 is the place before the first. A client gives the last cursor
//! it folded back on `session/resume` as `replayFrom: { type: '_ai.localix/after', cursor }`.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::SessionId;
use crate::wire::{Meta, Whole, WireError, present, text};

/// The `replayFrom` type ACP leaves to an implementation (`_`-prefixed): replay after a cursor.
pub const REPLAY_AFTER: &str = "_ai.localix/after";
/// The `replayFrom` type for a client that wants the newest part of a session's history first.
pub const REPLAY_TAIL: &str = "_ai.localix/tail";
/// The most turns a tail or a page holds, and what one holds when it does not say.
pub const MOST_TAIL_TURNS: u64 = 1_000;
/// The bytes of updates a tail or a page holds when it does not say.
pub const TAIL_BYTES: u64 = 2 * 1024 * 1024;
/// The most bytes a tail or a page may ask for.
pub const MOST_TAIL_BYTES: u64 = 16 * 1024 * 1024;

/// 8 to 32 URL-safe characters: one run of a stream (of a session, or of the session list).
fn epoch(text: &str) -> Option<&str> {
    let safe = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'-';
    ((8..=32).contains(&text.len()) && text.as_bytes().iter().all(safe)).then_some(text)
}

text!(
    /// One run of a stream: random per daemon run, or per stream made anew.
    Epoch,
    "an epoch",
    epoch
);

/// `digits` as a number when they are 1 to `most` digits without a leading zero (`0` itself is
/// one): the number parts of a cursor and a history mark.
fn whole(digits: &str, most: usize) -> Option<u64> {
    let bytes = digits.as_bytes();
    let canonical = bytes.len() == 1 || bytes.first().is_some_and(|first| *first != b'0');
    if !(1..=most).contains(&bytes.len()) || !canonical {
        return None;
    }
    digits.bytes().try_fold(0_u64, |sum, byte| {
        byte.is_ascii_digit()
            .then(|| sum * 10 + u64::from(byte - b'0'))
    })
}

/// A place in a stream, `<epoch>:<seq>`: `seq` at most 15 digits, so a JavaScript number holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Cursor {
    epoch: Epoch,
    seq: u64,
}

impl Cursor {
    /// The most a `seq` may be: fifteen nines.
    pub const MOST_SEQ: u64 = 999_999_999_999_999;

    /// The place `seq` in the run `epoch`; `None` past [`Cursor::MOST_SEQ`].
    #[must_use]
    pub fn new(epoch: Epoch, seq: u64) -> Option<Self> {
        (seq <= Self::MOST_SEQ).then_some(Self { epoch, seq })
    }

    /// The run of the stream it is a place in.
    #[must_use]
    pub fn epoch(&self) -> &Epoch {
        &self.epoch
    }

    /// How many updates of the run come before or at it.
    #[must_use]
    pub const fn seq(&self) -> u64 {
        self.seq
    }
}

impl TryFrom<String> for Cursor {
    type Error = WireError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let refused = || WireError::new("a cursor", &format!("{text:?}"));
        let (run, seq) = text.split_once(':').ok_or_else(refused)?;
        let seq = whole(seq, 15).ok_or_else(refused)?;
        let epoch = epoch(run)
            .map(|run| Epoch(run.to_owned()))
            .ok_or_else(refused)?;
        Ok(Self { epoch, seq })
    }
}

impl From<Cursor> for String {
    fn from(cursor: Cursor) -> Self {
        cursor.to_string()
    }
}

impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.epoch, self.seq)
    }
}

/// A place in the history the daemon keeps of a session, `<epoch>.<book>.<index>`: the stream's
/// epoch, which kept history (each replay kept is a new book) and the update it begins at, each
/// number at most 10 digits. Only the daemon makes one; a client gives it back as it was given.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct HistoryMark {
    epoch: Epoch,
    book: u64,
    index: u64,
}

impl HistoryMark {
    /// The most a book or an index may be: ten nines.
    pub const MOST: u64 = 9_999_999_999;

    /// The mark of `index` in `book` of the run `epoch`; `None` past [`HistoryMark::MOST`].
    #[must_use]
    pub fn new(epoch: Epoch, book: u64, index: u64) -> Option<Self> {
        (book <= Self::MOST && index <= Self::MOST).then_some(Self { epoch, book, index })
    }

    /// The run of the stream.
    #[must_use]
    pub fn epoch(&self) -> &Epoch {
        &self.epoch
    }

    /// Which kept history.
    #[must_use]
    pub const fn book(&self) -> u64 {
        self.book
    }

    /// The update it begins at.
    #[must_use]
    pub const fn index(&self) -> u64 {
        self.index
    }
}

impl TryFrom<String> for HistoryMark {
    type Error = WireError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let refused = || WireError::new("a history mark", &format!("{text:?}"));
        let mut parts = text.splitn(3, '.');
        let (Some(run), Some(book), Some(index)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(refused());
        };
        let (book, index) = (whole(book, 10), whole(index, 10));
        let epoch = epoch(run)
            .map(|run| Epoch(run.to_owned()))
            .ok_or_else(refused)?;
        match (book, index) {
            (Some(book), Some(index)) => Ok(Self { epoch, book, index }),
            _ => Err(refused()),
        }
    }
}

impl From<HistoryMark> for String {
    fn from(mark: HistoryMark) -> Self {
        mark.to_string()
    }
}

impl fmt::Display for HistoryMark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.epoch, self.book, self.index)
    }
}

/// How many turns a tail or a page holds, at most [`MOST_TAIL_TURNS`].
pub type TailTurns = Whole<1, MOST_TAIL_TURNS>;
/// How many bytes of updates a tail or a page holds, from 1 KiB to [`MOST_TAIL_BYTES`].
pub type TailBytes = Whole<1024, MOST_TAIL_BYTES>;

/// How much of a history a tail or a page holds, whichever ends it first: the newest `turns`
/// turns (a turn opens at a person's message), within `bytes` of updates as sent. A single turn
/// larger than `bytes` is cut between two updates, never inside one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct TailBounds {
    /// The most turns; [`MOST_TAIL_TURNS`] when not said.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub turns: Option<TailTurns>,
    /// The most bytes; [`TAIL_BYTES`] when not said.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub bytes: Option<TailBytes>,
}

/// `ai.localix/history` on the `replay_complete` of a tail, and in a page's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HistoryMeta {
    /// Where the history before what was sent can be read; absent when nothing older is kept.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub older: Option<HistoryMark>,
    /// False when the daemon keeps only the newest part of the history (the harness replayed
    /// more than it keeps), so the oldest turns cannot be read from it.
    pub complete: bool,
}

/// Why a client did not get every update after its cursor (`_ai.localix/session/gap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GapReason {
    /// The cursor is of another run of the stream: drop what was folded, the whole history
    /// follows.
    Restart,
    /// The cursor is older than what the daemon keeps: drop what was folded, the whole history
    /// follows.
    Expired,
    /// The client read too slowly; it resumes after `cursor` to have the rest.
    Behind,
}

/// `_ai.localix/session/gap`: a watcher did not get every update of a session after its cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct SessionGap {
    /// The session.
    pub session_id: SessionId,
    /// Whether the whole history follows or the client resumes.
    pub reason: GapReason,
    /// For `behind`, the last cursor the client was sent; resume after it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cursor: Option<Cursor>,
}

/// `session/resume`'s `replayFrom` for a client that has the session up to `cursor`
/// ([`REPLAY_AFTER`]): the updates after it, then `replay_complete`; a cursor the daemon cannot
/// resume from is answered with `_ai.localix/session/gap`, then the history (its newest part
/// when `tail` says how much).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct ReplayAfter {
    /// The last place the client folded.
    pub cursor: Cursor,
    /// How much history to send if the cursor cannot be resumed from.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub tail: Option<TailBounds>,
    /// ACP's extension space (`.nullish()`: `null` is none).
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `session/resume`'s `replayFrom` for a cold open that shows the latest turns first
/// ([`REPLAY_TAIL`]): the newest part of the history within its bounds, the updates after it,
/// then `replay_complete` carrying `ai.localix/history`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct ReplayTail {
    /// How much of the history.
    #[serde(flatten)]
    pub bounds: TailBounds,
    /// ACP's extension space (`.nullish()`: `null` is none).
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

crate::wire::objects!(TailBounds, HistoryMeta, SessionGap, ReplayAfter, ReplayTail,);
