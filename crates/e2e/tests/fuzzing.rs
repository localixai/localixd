//! The fuzz target `e2e_open`'s property on stable (V5), so CI checks it without nightly: every
//! seed in `fuzz/corpus/e2e_open` (and each opens as many messages as it was made to, so the
//! corpus a fuzzing run starts from stays meaningful as the wire changes), then random bytes in
//! each mode and the browser's genuine frames cut, flipped, dropped and reordered. Seeded, so a
//! failure repeats.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a failed property is the test's failure"
)]

#[path = "support/fuzzing.rs"]
mod fuzzing;

use std::path::{Path, PathBuf};

use fuzzing::{KEY, body, channels, first_frames, open, options};
use localixd_e2e::{CipherState, Sealer};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

fn config(cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(20_261_128),
        failure_persistence: None,
        ..Config::default()
    }
}

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/e2e_open")
}

/// The wire mode's input carrying `frames`.
fn wire_input(frames: &[&[u8]]) -> Vec<u8> {
    let mut data = vec![2];
    for frame in frames {
        data.extend_from_slice(&u16::try_from(frame.len()).unwrap().to_le_bytes());
        data.extend_from_slice(frame);
    }
    data
}

/// The corpus's seeds by name (`fuzz/corpus/e2e_open/<name>`), and how many messages each opens.
fn seeds() -> Vec<(&'static str, Vec<u8>, usize)> {
    let [open, pair] = first_frames();
    let (mut browser, _) = channels();
    let sealed: Vec<Vec<u8>> = (0..3).map(|k| browser.seal(&body(k)).unwrap()).collect();
    let mut flipped = sealed[0].clone();
    flipped[4] ^= 0x10;
    let cut = &sealed[1][..sealed[1].len() - 5];
    let first = |frame: &[u8]| [&[0], frame].concat();
    let raw = [&[1, 0][..], b"a body"].concat();
    // A deflated plaintext, as a sealer makes it, decrypted back under its key.
    let mut deflated = Sealer::new(CipherState::new(&KEY), options())
        .seal(&body(1))
        .unwrap();
    CipherState::new(&KEY).decrypt(&mut deflated).unwrap();
    vec![
        ("open-first-frame", first(&open), 1),
        ("pair-first-frame", first(&pair), 1),
        (
            "pair-other-nameplate",
            first(&[&pair[..1], &[0; 16], &pair[17..]].concat()),
            0,
        ),
        ("pair-no-nameplate", first(&pair[..9]), 0),
        ("unknown-kind", first(&[0x03, 1, 2, 3]), 0),
        ("plaintext-raw", raw, 1),
        ("plaintext-deflated", [&[1][..], &deflated].concat(), 1),
        (
            "sealed-frames",
            wire_input(&[&sealed[0], &sealed[1], &sealed[2]]),
            3,
        ),
        (
            "sealed-truncated",
            wire_input(&[&sealed[0], cut, &sealed[2]]),
            1,
        ),
        ("sealed-bit-flipped", wire_input(&[&flipped, &sealed[1]]), 0),
        ("sealed-replayed", wire_input(&[&sealed[0], &sealed[0]]), 1),
    ]
}

#[test]
fn every_seed_holds_the_property_and_opens_what_it_was_made_to() {
    let mut files = 0;
    for entry in std::fs::read_dir(corpus()).unwrap() {
        open(&std::fs::read(entry.unwrap().path()).unwrap());
        files += 1;
    }
    let made = seeds();
    assert!(files >= made.len(), "{files} seeds in the corpus");
    for (name, _, opens) in made {
        let seed = std::fs::read(corpus().join(name)).unwrap();
        assert_eq!(open(&seed), opens, "{name}");
    }
}

/// Writes the seeds `seeds()` makes into the corpus: run by hand when the wire changes.
#[test]
#[ignore = "writes fuzz/corpus/e2e_open; run by hand with --ignored when the wire changes"]
fn write_the_seeds() {
    std::fs::create_dir_all(corpus()).unwrap();
    for (name, bytes, _) in seeds() {
        std::fs::write(corpus().join(name), bytes).unwrap();
    }
}

/// The browser's first frames and sealed frames, so mutations start from what a peer sends.
fn genuine() -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let (mut browser, _) = channels();
    let sealed = (0..4).map(|k| browser.seal(&body(k)).unwrap()).collect();
    (first_frames().to_vec(), sealed)
}

#[derive(Debug, Clone)]
enum Change {
    Flip(usize, u8),
    Cut(usize),
    Drop,
    Swap,
    Keep,
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        (any::<usize>(), 0..8u8).prop_map(|(at, bit)| Change::Flip(at, bit)),
        any::<usize>().prop_map(Change::Cut),
        Just(Change::Drop),
        Just(Change::Swap),
        Just(Change::Keep),
    ]
}

/// `frames` with the frame at `at` changed.
fn changed(mut frames: Vec<Vec<u8>>, at: usize, change: &Change) -> Vec<Vec<u8>> {
    let len = frames.len();
    let at = at % len;
    match *change {
        Change::Flip(byte, bit) => {
            let frame = &mut frames[at];
            let byte = byte % frame.len();
            frame[byte] ^= 1 << bit;
        }
        Change::Cut(to) => {
            let frame = &mut frames[at];
            frame.truncate(to % frame.len());
        }
        Change::Drop => {
            frames.remove(at);
        }
        Change::Swap => frames.swap(at, (at + 1) % len),
        Change::Keep => {}
    }
    frames
}

proptest! {
    #![proptest_config(config(256))]

    #[test]
    fn random_bytes_in_every_mode_hold_the_property(
        mode in 0..3u8,
        rest in prop::collection::vec(any::<u8>(), 0..512),
    ) {
        open(&[&[mode][..], &rest].concat());
    }

    #[test]
    fn random_first_frames_of_each_kind_hold_the_property(
        kind in 1..=2u8,
        rest in prop::collection::vec(any::<u8>(), 0..160),
    ) {
        open(&[&[0, kind][..], &rest].concat());
    }

    #[test]
    fn a_changed_first_frame_is_refused(which in 0..2usize, change in change()) {
        let (first, _) = genuine();
        let frame = changed(vec![first[which].clone()], 0, &change).concat();
        let opens = open(&[&[0][..], &frame].concat());
        prop_assert_eq!(opens, usize::from(frame == first[which]), "{:?}", change);
    }

    #[test]
    fn changed_wire_frames_open_only_up_to_the_change(at in any::<usize>(), change in change()) {
        let (_, sealed) = genuine();
        let frames = changed(sealed.clone(), at, &change);
        let same = frames.iter().zip(&sealed).take_while(|(a, b)| a == b).count();
        let refs: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
        prop_assert_eq!(open(&wire_input(&refs)), same);
    }
}
