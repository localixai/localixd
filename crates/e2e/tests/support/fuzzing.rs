//! What the fuzz target `e2e_open` holds of any bytes (V5), shared by the target
//! (`fuzz/fuzz_targets/e2e_open.rs`, which takes this file by path) and by `tests/fuzzing.rs`,
//! which runs it on stable over the corpus and random bytes. It uses `localixd-e2e` and std alone,
//! as the fuzz workspace has nothing else.
//!
//! Every input meets real peers: a browser and a daemon with fixed static and ephemeral keys, so
//! one input replays one run exactly. The first byte picks what the rest is:
//! - 0: a stream's first frame, as the daemon reads it: the kind byte (`wire::Opening::read`),
//!   then `IK` message 1 or, after the nameplate, `XXpsk3` message 1, each under its prologue;
//! - 1: a plaintext a well-keyed peer seals, so the flags and the inflater see any bytes;
//! - anything else: the wire into the daemon's channel after a finished `IK` handshake, frames
//!   each behind a little-endian `u16` length, against the frames the browser sealed.
//!
//! What holds: nothing panics; nothing grows past `MAX_BODY` (bodies are bounded, a frame over
//! its limit is refused before it is read; the fuzz run adds libFuzzer's `-malloc_limit_mb`); a
//! message opens only when it is exactly what the peer sent, anything else is refused with the
//! typed error of its kind; and a refusal ends the channel: every later frame, the genuine next
//! one too, fails `Closed` with the first failure.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a property's failure is a panic, which the fuzzer catches"
)]

use localixd_e2e::ik::{IkInitiator, IkResponder};
use localixd_e2e::wire::{Header, Opening, OpeningError};
use localixd_e2e::xx::{XxInitiator, XxResponder};
use localixd_e2e::{
    CipherState, E2eError, FLAG_DEFLATE, Failure, FrameChannel, FrameOptions, KeyPair, Nameplate,
    Opener, Psk, Sealer, Start,
};

/// The largest body either end takes here: small, so an inflate bomb is cut short.
pub(crate) const MAX_BODY: usize = 64 * 1024;
const BROWSER: [u8; 32] = [0x11; 32];
const DAEMON: [u8; 32] = [0x22; 32];
const BROWSER_EPHEMERAL: [u8; 32] = [0x33; 32];
const DAEMON_EPHEMERAL: [u8; 32] = [0x44; 32];
const PSK: [u8; 32] = [0x55; 32];
const NAMEPLATE: [u8; 16] = [0x66; 16];
/// The key of the plaintext mode's one direction.
pub(crate) const KEY: [u8; 32] = [0x77; 32];

pub(crate) fn options() -> FrameOptions {
    FrameOptions::default().with_max_body_bytes(MAX_BODY)
}

/// The browser's `k`-th body: a short raw one, one that deflates, one that does not.
pub(crate) fn body(k: usize) -> Vec<u8> {
    match k % 3 {
        0 => b"initialize".to_vec(),
        1 => br#"{"jsonrpc":"2.0","method":"session/update"} "#
            .iter()
            .copied()
            .cycle()
            .take(2048)
            .collect(),
        _ => (0..1100u32)
            .map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()[3])
            .collect(),
    }
}

fn start<'a>(local: &'a KeyPair, prologue: &'a [u8], ephemeral: &'a KeyPair) -> Start<'a> {
    Start {
        local,
        prologue,
        fixed_ephemeral: Some(ephemeral),
    }
}

/// The browser's first frames: an open over `IK`, a pairing over `XXpsk3`.
pub(crate) fn first_frames() -> [Vec<u8>; 2] {
    let (browser, ephemeral) = (
        KeyPair::from_secret(&BROWSER),
        KeyPair::from_secret(&BROWSER_EPHEMERAL),
    );
    let daemon = KeyPair::from_secret(&DAEMON).public();
    let prologue = Header::Open.prologue();
    let (_, ik) = IkInitiator::new(start(&browser, &prologue, &ephemeral), &daemon)
        .unwrap()
        .write_first(b"initialize")
        .unwrap();
    let pair = Header::Pair(Nameplate::from_bytes(NAMEPLATE));
    let prologue = pair.prologue();
    let (_, xx) = XxInitiator::new(
        start(&browser, &prologue, &ephemeral),
        &Psk::from_bytes(PSK),
    )
    .unwrap()
    .write_first(b"")
    .unwrap();
    [Header::Open.frame(&ik), pair.frame(&xx)]
}

/// A finished `IK` handshake: the browser's channel and the daemon's.
pub(crate) fn channels() -> (FrameChannel, FrameChannel) {
    let keys =
        [BROWSER, DAEMON, BROWSER_EPHEMERAL, DAEMON_EPHEMERAL].map(|k| KeyPair::from_secret(&k));
    let [browser, daemon, browser_e, daemon_e] = &keys;
    let prologue = Header::Open.prologue();
    let (waiting, first) = IkInitiator::new(start(browser, &prologue, browser_e), &daemon.public())
        .unwrap()
        .write_first(b"initialize")
        .unwrap();
    let (answering, _) = IkResponder::new(start(daemon, &prologue, daemon_e))
        .unwrap()
        .read_first(&first)
        .unwrap();
    let (daemon_session, answer) = answering.write_answer(b"").unwrap();
    let (browser_session, _) = waiting.read_answer(&answer).unwrap();
    (
        browser_session.into_channel(options()),
        daemon_session.into_channel(options()),
    )
}

/// A refusal of what a peer could send: one of these kinds, never a state or a closed channel.
fn refused(error: &E2eError, kinds: &[Failure]) -> Failure {
    let failure = error.failure();
    assert!(kinds.contains(&failure), "refused as {failure:?}: {error}");
    failure
}

/// Holds the property for `data`; returns how many messages opened.
pub(crate) fn open(data: &[u8]) -> usize {
    match data.split_first() {
        None => 0,
        Some((0, rest)) => first_frame(rest),
        Some((1, rest)) => plaintext(rest),
        Some((_, rest)) => wire(rest),
    }
}

fn first_frame(frame: &[u8]) -> usize {
    let opening = match Opening::read(frame) {
        Ok(opening) => opening,
        Err(error) => {
            let pair_cut = frame.first() == Some(&0x02) && frame.len() < 17;
            let want = if pair_cut {
                OpeningError::NoNameplate
            } else {
                OpeningError::Unknown
            };
            assert_eq!(error, want);
            return 0;
        }
    };
    assert_eq!(opening.header.frame(opening.message), frame);
    let daemon = KeyPair::from_secret(&DAEMON);
    let prologue = opening.header.prologue();
    let start = Start::new(&daemon, &prologue);
    let [open, pair] = first_frames();
    let kinds = [Failure::Decrypt, Failure::Malformed, Failure::Key];
    let read = match opening.header {
        Header::Open => IkResponder::new(start)
            .unwrap()
            .read_first(opening.message)
            .map(|(answering, payload)| {
                assert_eq!(
                    answering.remote_static().unwrap(),
                    KeyPair::from_secret(&BROWSER).public()
                );
                assert_eq!(payload, b"initialize");
                open.as_slice()
            }),
        Header::Pair(_) => XxResponder::new(start, &Psk::from_bytes(PSK))
            .unwrap()
            .read_first(opening.message)
            .map(|(_, payload)| {
                assert_eq!(payload, b"");
                pair.as_slice()
            }),
    };
    match read {
        Ok(sent) => {
            assert_eq!(
                frame, sent,
                "a first frame the browser did not write opened"
            );
            1
        }
        Err(error) => {
            assert!(
                frame != open && frame != pair,
                "the browser's first frame was refused"
            );
            refused(&error, &kinds);
            0
        }
    }
}

fn plaintext(plain: &[u8]) -> usize {
    let mut sender = CipherState::new(&KEY);
    let mut frame = plain.to_vec();
    sender.encrypt(&mut frame).unwrap();
    let mut opener = Opener::new(CipherState::new(&KEY), options());
    let mut next = b"\0next".to_vec();
    sender.encrypt(&mut next).unwrap();
    match opener.open(frame) {
        Ok(body) => {
            assert!(body.len() <= MAX_BODY);
            if plain.first() == Some(&0) {
                assert_eq!(&*body, &plain[1..]);
            } else {
                assert_eq!(plain.first(), Some(&FLAG_DEFLATE));
            }
            assert_eq!(&*opener.open(next).unwrap(), b"next");
            1
        }
        Err(error) => {
            let kinds = [Failure::Malformed, Failure::Inflate, Failure::TooLarge];
            closed_after(refused(&error, &kinds), opener.open(next));
            0
        }
    }
}

/// The frames of the wire mode: each behind its `u16` length; a short last one takes the rest.
pub(crate) fn frames(mut rest: &[u8]) -> Vec<&[u8]> {
    let mut split = Vec::new();
    while let Some((&length, after)) = rest.split_first_chunk::<2>() {
        let at = usize::from(u16::from_le_bytes(length)).min(after.len());
        let (frame, more) = after.split_at(at);
        split.push(frame);
        rest = more;
    }
    split
}

fn wire(rest: &[u8]) -> usize {
    let (browser, daemon) = channels();
    let (mut sealer, mut opener): (Sealer, Opener) = (browser.split().0, daemon.split().1);
    let mut first: Option<Failure> = None;
    let mut count = 0;
    for (k, frame) in frames(rest).into_iter().enumerate() {
        let sent = sealer.seal(&body(k)).unwrap();
        let result = opener.open(frame.to_vec());
        if let Some(first) = first {
            closed_after(first, result);
            continue;
        }
        match result {
            Ok(got) => {
                assert_eq!(
                    frame,
                    sent.as_slice(),
                    "a frame the browser did not seal opened"
                );
                assert_eq!(*got, *body(k));
                count += 1;
            }
            Err(error) => {
                assert_ne!(frame, sent.as_slice(), "the browser's frame was refused");
                let kinds = [Failure::Decrypt, Failure::Malformed, Failure::TooLarge];
                first = Some(refused(&error, &kinds));
            }
        }
    }
    if let Some(first) = first {
        closed_after(first, opener.open(sealer.seal(b"after").unwrap()));
    }
    count
}

/// After a refusal of kind `first`, the channel opens nothing again.
fn closed_after<T: std::fmt::Debug>(first: Failure, result: Result<T, E2eError>) {
    match result {
        Err(E2eError::Closed { first: was }) => assert_eq!(was, first),
        other => panic!("after a refusal ({first:?}) a frame gave {other:?}"),
    }
}
