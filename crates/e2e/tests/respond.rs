//! The daemon's end of a stream's handshake (V1): an open to the pinned
//! key answers and both channels carry frames; another pinned key is `KeyMismatch`; a pairing
//! under the right code pairs and the browser's key is the daemon's identity's peer, a wrong code
//! fails at message 3; one flipped bit in any handshake message never serves the stream; a
//! replayed message 1 is answered anew and the first session's frames do not open on the second;
//! an unknown or empty first frame is `Outdated`. Seeded, so a failure repeats.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a failed property is the test's failure"
)]

use localixd_e2e::ik::{IkAwaitingAnswer, IkInitiator};
use localixd_e2e::respond::{First, Opened, Paired, first};
use localixd_e2e::wire::{Close, Header};
use localixd_e2e::xx::XxInitiator;
use localixd_e2e::{
    Failure, FrameChannel, FrameOptions, KeyPair, Nameplate, Psk, PublicKey, Session, Start,
};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

const NAMEPLATE: Nameplate = Nameplate::from_bytes([7; 16]);
const HELLO: &[u8] = br#"{"name":"a browser"}"#;

fn config(cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(20_261_128),
        failure_persistence: None,
        ..Config::default()
    }
}

/// The browser's first frame of an open to `pinned`, and its state waiting for the answer.
fn open_frame(browser: &KeyPair, pinned: &KeyPair) -> (IkAwaitingAnswer, Vec<u8>) {
    let prologue = Header::Open.prologue();
    let (waiting, one) = IkInitiator::new(Start::new(browser, &prologue), &pinned.public())
        .unwrap()
        .write_first(b"{\"method\":\"initialize\"}")
        .unwrap();
    (waiting, Header::Open.frame(&one))
}

fn admitted(daemon: &KeyPair, frame: &[u8]) -> Result<Opened, Close> {
    match first(daemon, frame)? {
        First::Open(verdict) => verdict.admit(FrameOptions::default()),
        // A first frame that reads as a pairing is no open: refused as one that did not open.
        First::Pair(_) => Err(Close::KeyMismatch),
    }
}

/// Frames cross both ways between a browser's session and the daemon's channel.
fn frames_cross(browser: Session, daemon: &mut FrameChannel) {
    let mut browser = browser.into_channel(FrameOptions::default());
    let sealed = browser.seal(b"to the daemon").unwrap();
    assert_eq!(&*daemon.open(sealed).unwrap(), b"to the daemon");
    let answer = daemon.seal(b"to the browser").unwrap();
    assert_eq!(&*browser.open(answer).unwrap(), b"to the browser");
}

#[test]
fn an_open_to_the_pinned_key_answers_and_both_channels_carry_frames() {
    let (browser, daemon) = (KeyPair::generate().unwrap(), KeyPair::generate().unwrap());
    let (waiting, frame) = open_frame(&browser, &daemon);
    let verdict = match first(&daemon, &frame).unwrap() {
        First::Open(verdict) => verdict,
        First::Pair(_) => panic!("an open read as a pairing"),
    };
    assert_eq!(verdict.key(), &browser.public());
    let mut opened = verdict.admit(FrameOptions::default()).unwrap();
    assert_eq!(opened.first, b"{\"method\":\"initialize\"}");
    assert_eq!(opened.key, browser.public());
    let (session, payload) = waiting.read_answer(&opened.reply).unwrap();
    assert_eq!(payload, b"");
    assert_eq!(session.remote_static(), daemon.public());
    frames_cross(session, &mut opened.channel);
}

#[test]
fn a_browser_that_pinned_another_key_is_a_key_mismatch() {
    let (browser, daemon, other) = (
        KeyPair::generate().unwrap(),
        KeyPair::generate().unwrap(),
        KeyPair::generate().unwrap(),
    );
    let (_waiting, frame) = open_frame(&browser, &other);
    assert_eq!(first(&daemon, &frame).err(), Some(Close::KeyMismatch));
}

/// What a pairing came to: the daemon's outcome, the browser's key, and the browser's session
/// when it got that far.
struct Pairing {
    daemon: Result<Paired, Close>,
    browser: PublicKey,
    session: Option<Session>,
}

/// A pairing under the browser's and the daemon's pre-shared keys, `flip` = (message, bit)
/// flipping one bit of message 1 (its whole frame), 2 or 3 on its way.
fn pairing(daemon: &KeyPair, psks: (&Psk, &Psk), flip: Option<(usize, usize)>) -> Pairing {
    let browser = KeyPair::generate().unwrap();
    let prologue = Header::Pair(NAMEPLATE).prologue();
    let changed = |which: usize, mut bytes: Vec<u8>| {
        if let Some((message, bit)) = flip
            && message == which
            && !bytes.is_empty()
        {
            let index = bit / 8 % bytes.len();
            bytes[index] ^= 1 << (bit % 8);
        }
        bytes
    };
    let ended = |daemon: Result<Paired, Close>, session: Option<Session>| Pairing {
        daemon,
        browser: browser.public(),
        session,
    };
    let (waiting, one) = XxInitiator::new(Start::new(&browser, &prologue), psks.0)
        .unwrap()
        .write_first(b"")
        .unwrap();
    let invite = match first(daemon, &changed(0, Header::Pair(NAMEPLATE).frame(&one))) {
        Ok(First::Pair(invite)) => invite,
        // A flipped kind byte that reads as an open is refused as one, never paired.
        Ok(First::Open(_)) => return ended(Err(Close::KeyMismatch), None),
        Err(close) => return ended(Err(close), None),
    };
    let (awaiting, two) = match invite.answer(daemon, psks.1) {
        Ok(answered) => answered,
        Err(close) => return ended(Err(close), None),
    };
    let Ok((confirming, _)) = waiting.read_second(&changed(1, two)) else {
        // The browser refuses the answer: the daemon waits, never paired, until the stream ends.
        return ended(Err(Close::Failed), None);
    };
    let (session, three) = confirming.write_third(HELLO).unwrap();
    let paired = awaiting.read_third(&changed(2, three), FrameOptions::default());
    ended(paired, Some(session))
}

#[test]
fn a_pairing_under_the_right_code_pairs_and_a_wrong_one_fails_at_message_three() {
    let daemon = KeyPair::generate().unwrap();
    let (psk, wrong) = (Psk::from_bytes([1; 32]), Psk::from_bytes([2; 32]));
    let done = pairing(&daemon, (&psk, &psk), None);
    let (mut paired, session) = (done.daemon.unwrap(), done.session.unwrap());
    assert_eq!(paired.hello, HELLO);
    assert_eq!(paired.key, done.browser);
    assert_eq!(session.remote_static(), daemon.public());
    frames_cross(session, &mut paired.channel);

    let refused = pairing(&daemon, (&psk, &wrong), None);
    assert!(
        refused.session.is_some(),
        "a wrong code is found only at message 3"
    );
    assert_eq!(refused.daemon.err(), Some(Close::Failed));
}

#[test]
fn a_replayed_open_is_answered_anew_and_the_first_sessions_frames_do_not_open_on_it() {
    let (browser, daemon) = (KeyPair::generate().unwrap(), KeyPair::generate().unwrap());
    let (waiting, frame) = open_frame(&browser, &daemon);
    let first_open = admitted(&daemon, &frame).unwrap();
    let mut replayed = admitted(&daemon, &frame).unwrap();
    assert_ne!(
        first_open.reply, replayed.reply,
        "a fresh ephemeral each time"
    );
    assert_eq!(replayed.first, first_open.first);
    let (session, _) = waiting.read_answer(&first_open.reply).unwrap();
    let mut browser = session.into_channel(FrameOptions::default());
    let sealed = browser.seal(b"under the first session").unwrap();
    let error = replayed.channel.open(sealed).unwrap_err();
    assert_eq!(error.failure(), Failure::Decrypt);
}

#[test]
fn an_unknown_or_empty_first_frame_is_outdated_and_a_cut_nameplate_failed() {
    let daemon = KeyPair::generate().unwrap();
    for frame in [&b""[..], &[0x00, 1, 2], &[0x03], &[0xff; 40]] {
        assert_eq!(
            first(&daemon, frame).err(),
            Some(Close::Outdated),
            "{frame:?}"
        );
    }
    assert_eq!(first(&daemon, &[0x02, 1, 2, 3]).err(), Some(Close::Failed));
}

proptest! {
    #![proptest_config(config(64))]

    /// One flipped bit in an open's message 1, anywhere in its frame, never lets it in.
    #[test]
    fn a_flipped_bit_in_an_open_is_closed(bit in 0usize..(1 + 96 + 23) * 8) {
        let (browser, daemon) = (KeyPair::generate().unwrap(), KeyPair::generate().unwrap());
        let (_waiting, mut frame) = open_frame(&browser, &daemon);
        let index = bit / 8 % frame.len();
        frame[index] ^= 1 << (bit % 8);
        prop_assert!(admitted(&daemon, &frame).is_err());
    }

    /// One flipped bit in any of a pairing's three messages never pairs it.
    #[test]
    fn a_flipped_bit_in_a_pairing_never_pairs(which in 0usize..3, bit in 0usize..4096) {
        let daemon = KeyPair::generate().unwrap();
        let psk = Psk::from_bytes([1; 32]);
        let done = pairing(&daemon, (&psk, &psk), Some((which, bit)));
        prop_assert!(done.daemon.is_err());
    }
}
