//! Properties of the handshakes, the clear header and pairing codes (V1): the same pre-shared key
//! pairs and each side learns the other's key; a wrong key, another prologue or any flipped bit
//! fails; a daemon without the pinned key cannot read; the header reads back what was written;
//! every typed string is a code or refused.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a failed property is the test's failure"
)]

#[path = "support/shared.rs"]
mod support;

use localixd_e2e::ik::{IkInitiator, IkResponder};
use localixd_e2e::wire::{Close, Header, Opening, OpeningError};
use localixd_e2e::xx::{XxInitiator, XxResponder};
use localixd_e2e::{
    E2eError, Failure, FrameOptions, KeyPair, Nameplate, PairingCode, Psk, Session, Start,
};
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

fn pair() -> impl Strategy<Value = KeyPair> {
    any::<[u8; 32]>().prop_map(|secret| KeyPair::from_secret(&secret))
}

/// A pairing under `browser_psk` and `daemon_psk`: both sessions, or the first failure.
#[expect(
    clippy::panic_in_result_fn,
    reason = "a helper of properties: the error is the step that failed, an assert what a finished step got"
)]
fn pairing(
    browser_psk: &Psk,
    daemon_psk: &Psk,
    prologues: (&[u8], &[u8]),
) -> Result<(Session, Session), E2eError> {
    let (browser, daemon) = (KeyPair::generate()?, KeyPair::generate()?);
    let (waiting, one) =
        XxInitiator::new(Start::new(&browser, prologues.0), browser_psk)?.write_first(b"")?;
    let (answering, _) =
        XxResponder::new(Start::new(&daemon, prologues.1), daemon_psk)?.read_first(&one)?;
    let (awaiting, two) = answering.write_second(b"")?;
    let (confirming, _) = waiting.read_second(&two)?;
    assert_eq!(confirming.remote_static()?, daemon.public());
    let (b, three) = confirming.write_third(br#"{"name":"a browser"}"#)?;
    let (d, hello) = awaiting.read_third(&three)?;
    assert_eq!(hello, br#"{"name":"a browser"}"#);
    assert_eq!(
        (b.remote_static(), d.remote_static()),
        (daemon.public(), browser.public())
    );
    Ok((b, d))
}

proptest! {
    #![proptest_config(config(32))]

    #[test]
    fn the_same_psk_pairs_and_frames_flow(psk in any::<[u8; 32]>()) {
        let psk = Psk::from_bytes(psk);
        let prologue = Header::Pair(Nameplate::from_bytes([7; 16])).prologue();
        let (b, d) = pairing(&psk, &psk, (&prologue, &prologue)).unwrap();
        let (mut b, mut d) = (b.into_channel(FrameOptions::default()), d.into_channel(FrameOptions::default()));
        prop_assert_eq!(&*d.open(b.seal(b"initialize").unwrap()).unwrap(), b"initialize");
    }

    #[test]
    fn a_wrong_psk_fails_whoever_holds_it(a in any::<[u8; 32]>(), b in any::<[u8; 32]>()) {
        prop_assume!(a != b);
        let prologue = Header::Pair(Nameplate::from_bytes([7; 16])).prologue();
        let failed = pairing(&Psk::from_bytes(a), &Psk::from_bytes(b), (&prologue, &prologue));
        prop_assert_eq!(failed.unwrap_err().failure(), Failure::Decrypt);
    }

    #[test]
    fn another_nameplate_in_the_prologue_fails(a in any::<[u8; 16]>(), b in any::<[u8; 16]>()) {
        prop_assume!(a != b);
        let psk = Psk::from_bytes([1; 32]);
        let (pa, pb) = (Header::Pair(Nameplate::from_bytes(a)).prologue(), Header::Pair(Nameplate::from_bytes(b)).prologue());
        prop_assert_eq!(pairing(&psk, &psk, (&pa, &pb)).unwrap_err().failure(), Failure::Decrypt);
    }

    #[test]
    fn ik_opens_only_for_the_pinned_key_and_any_flipped_bit_fails(
        browser in pair(), daemon in pair(), other in pair(), bit in any::<usize>(),
    ) {
        prop_assume!(daemon.public() != other.public());
        let prologue = Header::Open.prologue();
        let first = || IkInitiator::new(Start::new(&browser, &prologue), &daemon.public()).unwrap().write_first(b"initialize").unwrap().1;
        let responder = |key: &KeyPair| IkResponder::new(Start::new(key, &prologue)).unwrap();
        let (answering, said) = responder(&daemon).read_first(&first()).unwrap();
        prop_assert_eq!((said, answering.remote_static().unwrap()), (b"initialize".to_vec(), browser.public()));
        prop_assert_eq!(responder(&other).read_first(&first()).err().unwrap().failure(), Failure::Decrypt);
        let mut flipped = first();
        let bit = bit % (flipped.len() * 8);
        flipped[bit / 8] ^= 1 << (bit % 8);
        prop_assert!(responder(&daemon).read_first(&flipped).is_err());
    }

    #[test]
    fn the_header_reads_back_what_was_written(nameplate in any::<[u8; 16]>(), message in prop::collection::vec(any::<u8>(), 0..64), pair in any::<bool>()) {
        let header = if pair { Header::Pair(Nameplate::from_bytes(nameplate)) } else { Header::Open };
        let frame = header.frame(&message);
        prop_assert_eq!(Opening::read(&frame), Ok(Opening { header, message: &message }));
        prop_assert!(header.prologue().starts_with(b"localix-e2e/1\0"));
    }

    #[test]
    fn any_first_frame_is_read_or_refused(frame in prop::collection::vec(any::<u8>(), 0..40)) {
        match Opening::read(&frame) {
            Ok(opening) => prop_assert_eq!(opening.header.frame(opening.message), frame),
            Err(OpeningError::Unknown) => prop_assert!(!matches!(frame.first(), Some(1 | 2))),
            Err(OpeningError::NoNameplate) => prop_assert!(frame.len() < 17 && frame[0] == 2),
        }
    }

    #[test]
    fn any_string_reads_as_a_code_of_the_alphabet_or_is_refused(text in "\\PC{0,20}") {
        if let Ok(code) = PairingCode::parse(&text) {
            let shown = code.to_string();
            prop_assert!(shown.len() == 14 && shown.split('-').all(|g| g.len() == 4));
            prop_assert!(shown.chars().all(|c| c == '-' || "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c)));
        }
    }

    #[test]
    fn a_code_reads_back_as_itself_however_it_is_typed(entropy in any::<[u8; 8]>(), spaced in any::<bool>()) {
        let code = PairingCode::from_entropy(&entropy);
        let shown = code.to_string();
        let typed = if spaced { shown.replace('-', " ").to_lowercase() } else { shown.replace('-', "") };
        prop_assert_eq!(PairingCode::parse(&typed).unwrap().to_string(), shown);
    }
}

#[test]
fn new_codes_are_three_groups_of_four_and_differ() {
    let (a, b) = (
        PairingCode::generate().unwrap(),
        PairingCode::generate().unwrap(),
    );
    assert_ne!(a.to_string(), b.to_string());
    assert_eq!(
        PairingCode::parse(&a.to_string()).unwrap().to_string(),
        a.to_string()
    );
    assert!(!format!("{a:?}").contains(&a.to_string()));
}

#[test]
fn a_code_s_keys_are_its_own_and_the_same_for_any_typing() {
    let keys = PairingCode::parse("ABCD-EFGH-JKMN").unwrap().keys();
    let typed = PairingCode::parse("abcd efgh jkmn").unwrap().keys();
    assert_eq!(typed.psk.as_bytes(), keys.psk.as_bytes());
    assert_eq!(typed.nameplate, keys.nameplate);
    let other = PairingCode::parse("ABCD-EFGH-JKMP").unwrap().keys();
    assert!(other.psk.as_bytes() != keys.psk.as_bytes() && other.nameplate != keys.nameplate);
}

#[test]
fn close_codes_and_reasons_are_the_wire_s() {
    let all = [
        (Close::Failed, 4400, "e2e_failed"),
        (Close::KeyMismatch, 4400, "key_mismatch"),
        (Close::UnknownKey, 4403, "unknown_key"),
        (Close::Revoked, 4403, "revoked"),
        (Close::NoInvite, 4403, "no_invite"),
        (Close::Outdated, 4426, "update"),
    ];
    for (close, code, reason) in all {
        assert_eq!((close.code(), close.reason()), (code, reason));
    }
    assert_eq!(OpeningError::Unknown.close(), Close::Outdated);
    assert_eq!(Opening::read(&[0x03]), Err(OpeningError::Unknown));
}
