//! One read in flight per path, each wait given up on at its due moment: a read that never
//! answers is late, and one still in flight is joined, not asked again; once a read answers, the
//! next asks afresh (a read that fails is the adapter's: `crates/fs/tests/fs/bounded.rs`); a
//! read past its deadline is unreadable. And a property against a model (V1).

use std::collections::BTreeMap;

use localixd_contracts::time::Now;
use localixd_files::bounded::{READ_DEADLINE, Reads};
use proptest::prelude::*;

fn at(millis: u64) -> Now {
    Now::from_millis(millis)
}

const DEADLINE: u64 = 2000;

#[test]
fn a_read_that_never_answers_is_late_one_still_in_flight_is_joined_not_asked_again() {
    assert_eq!(READ_DEADLINE.as_millis(), u128::from(DEADLINE));
    let mut reads: Reads<&str, u8> = Reads::new();
    let mut late = Vec::new();
    assert!(reads.ask(at(0), "/stuck", 1));
    assert_eq!(reads.next_due(), Some(at(DEADLINE)));
    reads.on_due(at(DEADLINE - 1), &mut late);
    assert_eq!(late, Vec::<(&str, u8)>::new());
    reads.on_due(at(DEADLINE), &mut late);
    assert_eq!(late, [("/stuck", 1)]);
    assert!(
        !reads.ask(at(DEADLINE), "/stuck", 2),
        "joined, not asked again"
    );
    assert!(reads.ask(at(DEADLINE), "/fine", 3));
    assert_eq!(reads.answered(&"/fine"), [3]);
    // The stuck read answers at last: the wait still on it hears, and the next ask reads again.
    assert_eq!(reads.answered(&"/stuck"), [2]);
    assert!(reads.ask(at(DEADLINE + 1), "/stuck", 4));
}

#[test]
fn once_a_read_answers_the_next_asks_afresh() {
    let mut reads: Reads<&str, u8> = Reads::new();
    assert!(reads.ask(at(0), "/x", 1));
    assert_eq!(reads.answered(&"/x"), [1]);
    assert!(!reads.in_flight(&"/x"));
    assert!(reads.ask(at(0), "/x", 2));
    assert_eq!(reads.next_due(), Some(at(DEADLINE)));
    assert_eq!(reads.answered(&"/x"), [2]);
    assert_eq!(
        reads.next_due(),
        None,
        "an answered wait has no due moment left"
    );
}

#[derive(Debug, Clone)]
enum Step {
    Ask(u8),
    Answer(u8),
    Pass(u64),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0_u8..3).prop_map(Step::Ask),
        (0_u8..3).prop_map(Step::Answer),
        (0_u64..1500).prop_map(Step::Pass),
    ]
}

/// The model: per key, whether a read runs, and the waits on it with their due moments.
#[derive(Default)]
struct Model {
    running: BTreeMap<u8, Vec<(u32, u64)>>,
}

proptest! {
    #![proptest_config(super::config(512))]

    /// Any sequence of asks, answers and time passing: a read is started only for a key with
    /// none in flight; every wait hears exactly once, from its read's answer or at its deadline,
    /// never after it; and nothing is due that is not a wait's deadline.
    #[test]
    fn every_wait_hears_once_by_its_deadline(steps in prop::collection::vec(step(), 0..60)) {
        let mut reads: Reads<u8, u32> = Reads::new();
        let mut model = Model::default();
        let (mut now, mut waits, mut late) = (0_u64, 0_u32, Vec::new());
        for step in steps {
            match step {
                Step::Ask(key) => {
                    waits += 1;
                    let started = reads.ask(at(now), key, waits);
                    let entry = model.running.entry(key);
                    let fresh = matches!(entry, std::collections::btree_map::Entry::Vacant(_));
                    entry.or_default().push((waits, now + DEADLINE));
                    prop_assert_eq!(started, fresh);
                }
                Step::Answer(key) => {
                    let heard = reads.answered(&key);
                    let expected: Vec<u32> = model
                        .running
                        .remove(&key)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|(wait, _)| wait)
                        .collect();
                    prop_assert_eq!(heard, expected);
                }
                Step::Pass(by) => {
                    now += by;
                    late.clear();
                    reads.on_due(at(now), &mut late);
                    let mut expected = Vec::new();
                    for (&key, waiting) in &mut model.running {
                        waiting.retain(|&(wait, due)| {
                            let gone = due <= now;
                            if gone {
                                expected.push((due, wait, key));
                            }
                            !gone
                        });
                    }
                    expected.sort_unstable();
                    let expected: Vec<(u8, u32)> =
                        expected.into_iter().map(|(_, wait, key)| (key, wait)).collect();
                    prop_assert_eq!(&late, &expected);
                }
            }
            let due = model.running.values().flatten().map(|&(_, due)| due).min();
            prop_assert_eq!(reads.next_due(), due.map(at));
        }
    }
}
