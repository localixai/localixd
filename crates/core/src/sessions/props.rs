//! The book, its pages and the stream's cursors against simple models (AGENTS.md V1), seeded by
//! proptest so a failure repeats: any history paged back from its end gives every note once, in
//! order, each page where the model says it starts; any run of updates under any limits resumes
//! a cursor exactly where the model's window of kept updates says.

use proptest::prelude::*;
use serde_json::{Value, json};

use super::book::{Bounds, History};
use super::stream::Stream;
use super::streams::Limits;
use super::streams::epoch_of;

/// Where the model says the page before `end` starts: the oldest turn opening within both
/// bounds; all of it when it fits whole; else cut between two notes, at least one given.
fn model_start(notes: &[(bool, usize)], end: usize, bounds: Bounds) -> usize {
    let opens = |at: usize| notes[at].0 && (at == 0 || !notes[at - 1].0);
    let bytes = |from: usize| notes[from..end].iter().map(|note| note.1).sum::<usize>();
    let openings = |from: usize| (from..end).filter(|at| opens(*at)).count();
    if end == 0 || (bytes(0) <= bounds.bytes && openings(0) < bounds.turns) {
        return 0;
    }
    let fitting = (0..end)
        .filter(|at| opens(*at) && bytes(*at) <= bounds.bytes && openings(*at) <= bounds.turns)
        .min();
    fitting.unwrap_or_else(|| {
        let cut = (0..end)
            .find(|at| bytes(*at) <= bounds.bytes)
            .unwrap_or(end);
        cut.min(end - 1)
    })
}

fn history_of(notes: &[(bool, usize)]) -> History {
    let mut history = History::default();
    for (at, (person, size)) in notes.iter().enumerate() {
        let json = format!("{at:0>width$}", width = (*size).max(4));
        history.append(json.into(), *person);
    }
    history
}

fn notes() -> impl Strategy<Value = Vec<(bool, usize)>> {
    prop::collection::vec((any::<bool>(), 4..40_usize), 0..80)
}

fn bounds() -> impl Strategy<Value = Bounds> {
    (1..6_usize, 4..200_usize).prop_map(|(turns, bytes)| Bounds { turns, bytes })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn paging_back_gives_every_note_once_in_order_each_page_where_the_model_starts_it(
        notes in notes(),
        pages in prop::collection::vec(bounds(), 1..8),
    ) {
        let notes: Vec<(bool, usize)> =
            notes.into_iter().map(|(person, size)| (person, size.max(4))).collect();
        let history = history_of(&notes);
        let mut end = history.len();
        let mut read: Vec<String> = Vec::new();
        let mut turn = 0;
        while end > 0 {
            let bounds = pages[turn % pages.len()];
            turn += 1;
            let start = history.start_before(end, bounds);
            prop_assert_eq!(start, model_start(&notes, end, bounds));
            prop_assert!(start < end, "a page always moves back");
            let page: Vec<String> = history.notes(start, end).map(str::to_owned).collect();
            read.splice(0..0, page);
            end = start;
        }
        let all: Vec<String> = history.notes(0, history.len()).map(str::to_owned).collect();
        prop_assert_eq!(read, all);
    }

    #[test]
    fn a_cursor_resumes_where_the_models_window_of_kept_updates_says(
        sizes in prop::collection::vec(1..300_usize, 0..120),
        updates in 1..30_usize,
        bytes in 400..6_000_usize,
        asked in prop::collection::vec(0..130_u64, 1..10),
    ) {
        let limits = Limits { updates, bytes, total_bytes: usize::MAX };
        let mut stream = Stream::new(epoch_of(7, 7), limits, true);
        let mut kept: Vec<(u64, usize)> = Vec::new();
        for (at, size) in sizes.iter().enumerate() {
            let note = json!({ "update": { "sessionUpdate": "tool_call_update", "text": "x".repeat(*size) } });
            let numbered = stream.push(note, u64::try_from(at).unwrap());
            let len = serde_json::to_string(&numbered.note).unwrap().len();
            kept.push((numbered.seq, len));
        }
        // The model: the newest updates that fit both limits (and, while the stream is whole,
        // nothing older goes before the empty book does).
        let floor = stream.floor();
        let window: Vec<u64> = kept.iter().map(|(seq, _)| *seq).filter(|seq| *seq >= floor).collect();
        let held: usize = kept.iter().filter(|(seq, _)| *seq >= floor).map(|(_, len)| *len).sum();
        prop_assert!(window.len() <= updates);
        prop_assert!(held <= bytes || window.len() <= 1);
        let last = stream.last();
        for seq in asked {
            let cursor = stream.cursor(seq).unwrap();
            let want = if seq > last || seq + 1 < floor { Err(()) } else { Ok(seq) };
            prop_assert_eq!(stream.resume(&cursor).ok(), want.ok());
            if want.is_ok() {
                let seqs: Vec<u64> = stream
                    .after(seq)
                    .map(|json| serde_json::from_str::<Value>(json).unwrap())
                    .map(|note| {
                        let cursor = note["_meta"]["ai.localix/cursor"].as_str().unwrap().to_owned();
                        cursor.rsplit(':').next().unwrap().parse::<u64>().unwrap()
                    })
                    .collect();
                let model: Vec<u64> = window.iter().copied().filter(|kept| *kept > seq).collect();
                prop_assert_eq!(seqs, model);
            }
        }
    }
}
