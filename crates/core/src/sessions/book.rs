//! The book: a session's history as its harness last replayed it, then what its turns added. Each
//! note is an update as JSON, unnumbered, as a replay gives it; the notes that open a turn (a
//! person's message after anything else) are marked as they are written, so the newest turns are
//! found without reading the notes again. Bounded as a stream is (S6): past its limits the oldest
//! notes go, and what is left is only the newest part (`complete` false).
//!
//! Sizes are bytes of the JSON as sent: a character outside ASCII counts as each of its bytes, so a
//! tail of such text holds fewer updates than one of ASCII.

use std::collections::VecDeque;

use localixd_contracts::stream::{MOST_TAIL_TURNS, TAIL_BYTES, TailBounds};

use super::places::PlaceState;

/// How much of a history a tail or a page holds, nothing left unsaid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Bounds {
    /// The most turns.
    pub(crate) turns: usize,
    /// The most bytes.
    pub(crate) bytes: usize,
}

impl Bounds {
    /// What a client asked for, with the defaults for what it did not say.
    pub(crate) fn of(asked: TailBounds) -> Self {
        let turns = asked
            .turns
            .map_or(MOST_TAIL_TURNS, localixd_contracts::wire::Whole::get);
        let bytes = asked
            .bytes
            .map_or(TAIL_BYTES, localixd_contracts::wire::Whole::get);
        Self {
            turns: usize::try_from(turns).unwrap_or(usize::MAX),
            bytes: usize::try_from(bytes).unwrap_or(usize::MAX),
        }
    }
}

/// A history: its notes, the turns they open, and whether it is all of it.
#[derive(Debug, Clone)]
pub(crate) struct History {
    notes: VecDeque<Box<str>>,
    /// The positions of the notes that open a turn, counted from the first note ever written.
    turns: VecDeque<usize>,
    /// How many notes were dropped from the front: positions above are less this.
    dropped: usize,
    bytes: usize,
    complete: bool,
    person_last: bool,
    /// Where its last note stands, so updates kept after it go on from there (`places.rs`).
    pub(crate) places: PlaceState,
}

impl Default for History {
    fn default() -> Self {
        Self {
            notes: VecDeque::new(),
            turns: VecDeque::new(),
            dropped: 0,
            bytes: 0,
            complete: true,
            person_last: false,
            places: PlaceState::default(),
        }
    }
}

impl History {
    /// How many notes it holds.
    pub(crate) fn len(&self) -> usize {
        self.notes.len()
    }

    /// Their bytes.
    pub(crate) const fn bytes(&self) -> usize {
        self.bytes
    }

    /// Whether it holds the whole history, not only its newest part.
    pub(crate) const fn complete(&self) -> bool {
        self.complete
    }

    /// The note at `index` (0 the oldest held).
    pub(crate) fn note(&self, index: usize) -> Option<&str> {
        self.notes.get(index).map(AsRef::as_ref)
    }

    /// The notes from `start` to `end`, oldest first.
    pub(crate) fn notes(&self, start: usize, end: usize) -> impl Iterator<Item = &str> {
        self.notes
            .range(start.min(end)..end.min(self.notes.len()))
            .map(AsRef::as_ref)
    }

    /// Appends a note; `person` when it is a person's message, which opens a turn after anything
    /// else.
    pub(crate) fn append(&mut self, json: Box<str>, person: bool) {
        if person && !self.person_last {
            self.turns.push_back(self.dropped + self.notes.len());
        }
        self.person_last = person;
        self.bytes += json.len();
        self.notes.push_back(json);
    }

    /// Drops the oldest note: the history is no longer complete. False when none is left.
    pub(crate) fn drop_oldest(&mut self) -> bool {
        let Some(json) = self.notes.pop_front() else {
            return false;
        };
        self.dropped += 1;
        self.bytes -= json.len();
        self.complete = false;
        while self.turns.front().is_some_and(|at| *at < self.dropped) {
            self.turns.pop_front();
        }
        true
    }

    /// Drops the oldest notes until it holds at most `updates` notes of at most `bytes`.
    pub(crate) fn bound(&mut self, updates: usize, bytes: usize) {
        while (self.len() > updates || self.bytes > bytes) && self.drop_oldest() {}
    }

    /// The position (from the oldest held) of turn opening `at`, in the order they were written.
    fn opening(&self, at: usize) -> Option<usize> {
        self.turns.get(at).map(|position| position - self.dropped)
    }

    /// How many turn openings come before note `end`.
    fn openings_before(&self, end: usize) -> usize {
        let end = end + self.dropped;
        self.turns.partition_point(|position| *position < end)
    }

    /// Where the newest part before note `end` starts, within `bounds`: at the opening of a
    /// turn, as many turns back as the bounds allow. A turn too large for the bytes alone is cut
    /// between two notes (at least one note is given), so a page always moves back.
    pub(crate) fn start_before(&self, end: usize, bounds: Bounds) -> usize {
        let end = end.min(self.len());
        let mut bytes = 0_usize;
        let mut turns = 0_usize;
        let mut best: Option<usize> = None;
        let mut opening = self.openings_before(end);
        for index in (0..end).rev() {
            bytes += self.note(index).map_or(0, str::len);
            if bytes > bounds.bytes {
                return best.unwrap_or_else(|| (index + 1).min(end.saturating_sub(1)));
            }
            if opening == 0 || self.opening(opening - 1) != Some(index) {
                continue;
            }
            opening -= 1;
            best = Some(index);
            turns += 1;
            if turns >= bounds.turns {
                return index;
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(notes: &[(&str, bool)]) -> History {
        let mut history = History::default();
        for (json, person) in notes {
            history.append((*json).into(), *person);
        }
        history
    }

    const WIDE: Bounds = Bounds {
        turns: 1_000,
        bytes: 1 << 20,
    };

    #[test]
    fn a_turn_opens_at_a_persons_message_after_anything_else() {
        let history = written(&[("u1", true), ("u2", true), ("a1", false), ("u3", true)]);
        assert_eq!(history.turns, [0, 3]);
        assert_eq!(history.start_before(4, Bounds { turns: 1, ..WIDE }), 3);
        assert_eq!(history.start_before(3, Bounds { turns: 1, ..WIDE }), 0);
        assert_eq!(history.start_before(4, WIDE), 0);
    }

    #[test]
    fn a_turn_larger_than_the_bytes_is_cut_between_notes_and_a_page_always_moves_back() {
        let history = written(&[("u", true), ("aaaa", false), ("bbbb", false)]);
        let tight = Bounds { turns: 5, bytes: 5 };
        assert_eq!(history.start_before(3, tight), 2);
        let tiny = Bounds { turns: 5, bytes: 1 };
        assert_eq!(history.start_before(3, tiny), 2);
        assert_eq!(history.start_before(1, tiny), 0);
    }

    #[test]
    fn dropping_the_oldest_keeps_the_newest_and_says_it_is_not_complete() {
        let mut history = written(&[("u1", true), ("a1", false), ("u2", true), ("a2", false)]);
        history.bound(3, usize::MAX);
        assert!(!history.complete());
        assert_eq!(history.len(), 3);
        assert_eq!(history.note(0), Some("a1"));
        assert_eq!(history.start_before(3, Bounds { turns: 1, ..WIDE }), 1);
        history.bound(1, usize::MAX);
        assert_eq!(history.start_before(1, WIDE), 0);
        assert_eq!(history.bytes(), 2);
    }
}
