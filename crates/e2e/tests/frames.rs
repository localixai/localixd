//! Properties of the frame channel against a model (V1): what is sealed
//! opens, in order, both ways, across rekeys; compression only from 1 KiB and only when smaller;
//! the nonce moves on with every frame; and anything a relay changes (a flipped bit, a dropped,
//! repeated, reordered, cut, reflected or foreign frame) fails at that frame and ends the
//! direction, every later open failing `Closed`. Seeded, so a failure repeats.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a failed property is the test's failure"
)]

#[path = "support/shared.rs"]
mod support;

use std::num::NonZeroU64;

use localixd_e2e::{
    COMPRESS_FROM, CipherState, Failure, FrameChannel, FrameOptions, Opener, Sealer, TAG_BYTES,
};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use support::{body, ik_sessions};

/// A fixed seed, so a failure repeats.
const SEED: u64 = 20_261_128;

fn config(cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        ..Config::default()
    }
}

#[derive(Debug, Clone)]
struct Message {
    bytes: Vec<u8>,
    from_browser: bool,
}

fn message(max: usize) -> impl Strategy<Value = Message> {
    (0..=max, any::<bool>(), any::<bool>(), any::<u32>()).prop_map(
        |(n, compressible, from_browser, seed)| Message {
            bytes: body(n, compressible, seed),
            from_browser,
        },
    )
}

fn ends(options: FrameOptions) -> (FrameChannel, FrameChannel) {
    let (browser, daemon) = ik_sessions();
    (browser.into_channel(options), daemon.into_channel(options))
}

/// One direction's sealer and opener over one fresh key.
fn direction(every: u64) -> (Sealer, Opener) {
    let options = FrameOptions::default().with_rekey_every(NonZeroU64::new(every).unwrap());
    let (browser, daemon) = ends(options);
    (browser.split().0, daemon.split().1)
}

proptest! {
    #![proptest_config(config(64))]

    #[test]
    fn what_is_sealed_opens_in_order_both_ways(
        messages in prop::collection::vec(message(4096), 0..40),
        every in 1_u64..6,
    ) {
        let options = FrameOptions::default().with_rekey_every(NonZeroU64::new(every).unwrap());
        let (mut browser, mut daemon) = ends(options);
        for m in &messages {
            let (from, to) = if m.from_browser { (&mut browser, &mut daemon) } else { (&mut daemon, &mut browser) };
            let frame = from.seal(&m.bytes).unwrap();
            prop_assert_eq!(&*to.open(frame).unwrap(), &m.bytes[..]);
        }
    }

    #[test]
    fn compresses_only_from_1_kib_and_only_when_smaller(m in message(3 * COMPRESS_FROM)) {
        let (mut sealer, mut opener) = direction(1 << 20);
        let frame = sealer.seal(&m.bytes).unwrap();
        let plain = 1 + m.bytes.len() + TAG_BYTES;
        if m.bytes.len() < COMPRESS_FROM {
            prop_assert_eq!(frame.len(), plain);
        } else {
            prop_assert!(frame.len() <= plain);
        }
        prop_assert_eq!(&*opener.open(frame).unwrap(), &m.bytes[..]);
    }

    /// What the fuzz target `e2e_frame_open` asks, run here on every test: any plaintext a
    /// well-keyed peer seals opens within the limit or fails typed, never panics.
    #[test]
    fn any_plaintext_a_peer_seals_opens_within_the_limit_or_fails(
        deflated in any::<bool>(), rest in prop::collection::vec(any::<u8>(), 0..512),
    ) {
        let mut plaintext = if deflated { vec![1] } else { Vec::new() };
        plaintext.extend_from_slice(&rest);
        CipherState::new(&[5; 32]).encrypt(&mut plaintext).unwrap();
        let options = FrameOptions::default().with_max_body_bytes(1024);
        match Opener::new(CipherState::new(&[5; 32]), options).open(plaintext) {
            Ok(body) => prop_assert!(body.len() <= 1024),
            Err(error) => prop_assert!(error.failure() != Failure::Closed),
        }
    }

    #[test]
    fn the_nonce_moves_on_with_every_message_across_rekeys(count in 1_usize..64, every in 1_u64..8) {
        let options = FrameOptions::default().with_rekey_every(NonZeroU64::new(every).unwrap());
        let mut cipher = CipherState::new(&[9; 32]);
        let mut sealer = Sealer::new(CipherState::new(&[9; 32]), options);
        let mut frames = std::collections::HashSet::new();
        for n in 0..count {
            // The model: a counter that only goes up; a rekey keeps it.
            prop_assert_eq!(cipher.nonce(), u64::try_from(n).unwrap());
            cipher.encrypt(&mut b"same".to_vec()).unwrap();
            prop_assert!(frames.insert(sealer.seal(b"same body").unwrap()), "a frame repeated");
        }
    }

    #[test]
    fn anything_a_relay_changes_fails_there_and_ends_the_direction(
        bodies in prop::collection::vec(message(2048), 2..12),
        tamper in tamper(),
        every in 1_u64..4,
    ) {
        let options = FrameOptions::default().with_rekey_every(NonZeroU64::new(every).unwrap());
        let (browser, daemon) = ends(options);
        let ((mut sealer, _), (mut back, mut opener)) = (browser.split(), daemon.split());
        let frames: Vec<Vec<u8>> = bodies.iter().map(|m| sealer.seal(&m.bytes).unwrap()).collect();
        let at = tamper.at(frames.len());
        let delivered = tamper.apply(frames, &mut back, every);
        let mut verdicts = delivered.into_iter().map(|frame| opener.open(frame).map(|_| ()));
        for _ in 0..at {
            prop_assert!(verdicts.next().unwrap().is_ok(), "an untouched frame failed");
        }
        let failed = verdicts.next().unwrap().unwrap_err().failure();
        prop_assert!(failed != Failure::Closed, "the tampered frame itself fails");
        for rest in verdicts {
            prop_assert_eq!(rest.unwrap_err().failure(), Failure::Closed);
        }
        prop_assert_eq!(opener.open(Vec::new()).unwrap_err().failure(), Failure::Closed);
    }
}

/// One change a relay could make to a run of frames, at an index the run is cut to.
#[derive(Debug, Clone)]
enum Tamper {
    Flip {
        at: usize,
        bit: usize,
    },
    Drop {
        at: usize,
    },
    Repeat {
        at: usize,
    },
    Reorder {
        at: usize,
    },
    Cut {
        at: usize,
        keep: usize,
    },
    /// The frame goes back to its sender's own opener (the other direction's key).
    Reflect {
        at: usize,
    },
    /// A frame of another stream in its place.
    Foreign {
        at: usize,
    },
}

fn tamper() -> impl Strategy<Value = Tamper> {
    let at = any::<prop::sample::Index>();
    prop_oneof![
        (at.clone(), any::<usize>()).prop_map(|(at, bit)| Tamper::Flip {
            at: at.index(usize::MAX),
            bit
        }),
        at.clone().prop_map(|at| Tamper::Drop {
            at: at.index(usize::MAX)
        }),
        at.clone().prop_map(|at| Tamper::Repeat {
            at: at.index(usize::MAX)
        }),
        at.clone().prop_map(|at| Tamper::Reorder {
            at: at.index(usize::MAX)
        }),
        (at.clone(), any::<usize>()).prop_map(|(at, keep)| Tamper::Cut {
            at: at.index(usize::MAX),
            keep
        }),
        at.clone().prop_map(|at| Tamper::Reflect {
            at: at.index(usize::MAX)
        }),
        at.prop_map(|at| Tamper::Foreign {
            at: at.index(usize::MAX)
        }),
    ]
}

impl Tamper {
    /// The index of the first frame that must fail, in a run of `len` (at least 2).
    fn at(&self, len: usize) -> usize {
        match *self {
            Self::Flip { at, .. }
            | Self::Cut { at, .. }
            | Self::Reflect { at }
            | Self::Foreign { at } => at % len,
            // What is dropped or swapped needs a frame after it; a repeat fails on the copy.
            Self::Drop { at } | Self::Reorder { at } => at % (len - 1),
            Self::Repeat { at } => at % len + 1,
        }
    }

    /// The frames as delivered: up to and including the first that must fail. `back` is the
    /// receiving end's own sealer, which a reflected frame comes from.
    fn apply(&self, mut frames: Vec<Vec<u8>>, back: &mut Sealer, every: u64) -> Vec<Vec<u8>> {
        let at = self.at(frames.len());
        match *self {
            Self::Flip { bit, .. } => {
                let frame = &mut frames[at];
                let bit = bit % (frame.len() * 8);
                frame[bit / 8] ^= 1 << (bit % 8);
            }
            Self::Drop { .. } => drop(frames.remove(at)),
            Self::Repeat { .. } => frames.insert(at, frames[at - 1].clone()),
            Self::Reorder { .. } => frames.swap(at, at + 1),
            Self::Cut { keep, .. } => {
                let frame = &mut frames[at];
                frame.truncate(keep % frame.len());
            }
            // The receiving end's own sealer, or another stream's, seals the replacement under
            // the same nonce.
            Self::Reflect { .. } => frames[at] = same_nonce(back, at),
            Self::Foreign { .. } => frames[at] = same_nonce(&mut direction(every).0, at),
        }
        frames.truncate(at + 1);
        frames
    }
}

/// The frame `sealer` makes at position `at` (it has sealed nothing yet).
fn same_nonce(sealer: &mut Sealer, at: usize) -> Vec<u8> {
    (0..=at)
        .map(|_| sealer.seal(b"elsewhere").unwrap())
        .last()
        .unwrap()
}

#[test]
fn a_frame_sent_back_to_its_sender_fails() {
    let (browser, _daemon) = ends(FrameOptions::default());
    let (mut sealer, mut opener) = browser.split();
    let frame = sealer.seal(b"to the daemon").unwrap();
    assert_eq!(opener.open(frame).unwrap_err().failure(), Failure::Decrypt);
}

#[test]
fn messages_up_to_1_mib_compressible_or_not() {
    let (mut sealer, mut opener) = direction(3);
    for (n, compressible) in [
        (1 << 20, true),
        (1 << 20, false),
        (65_536, false),
        (1, true),
    ] {
        let bytes = body(n, compressible, 7);
        let frame = sealer.seal(&bytes).unwrap();
        assert_eq!(&*opener.open(frame).unwrap(), &bytes[..]);
    }
}

#[test]
fn a_body_over_the_limit_is_refused_before_sealing_and_inflating_past_it_fails() {
    let small = FrameOptions::default().with_max_body_bytes(4096);
    let mut limited = Sealer::new(CipherState::new(&[1; 32]), small);
    assert_eq!(
        limited.seal(&[0; 4097]).unwrap_err().failure(),
        Failure::TooLarge
    );
    assert_eq!(limited.seal(b"").unwrap_err().failure(), Failure::Closed);
    // 8 KiB of zeros deflate to a few bytes: the frame is small, its body is not.
    let mut sender = Sealer::new(CipherState::new(&[2; 32]), FrameOptions::default());
    let frame = sender.seal(&[0; 8192]).unwrap();
    assert!(frame.len() < 100);
    let mut opener = Opener::new(CipherState::new(&[2; 32]), small);
    assert_eq!(opener.open(frame).unwrap_err().failure(), Failure::TooLarge);
}
