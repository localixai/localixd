//! This crate against the interop vectors (`fixtures/interop.json`; V4), the contract the
//! browser's side passes too: the same handshake bytes from the same keys, every recorded frame
//! opened, every uncompressed frame sealed to the same bytes, the same verdict on every plaintext
//! a peer could send, the same codes, keys and fingerprints. The other way, `rust-frames.json` is
//! what this crate seals today, which the browser's side must open (`fixtures/README.md`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

#[path = "support/shared.rs"]
mod support;

use localixd_e2e::ik::{IkInitiator, IkResponder};
use localixd_e2e::wire::{Header, Opening};
use localixd_e2e::xx::{XxInitiator, XxResponder};
use localixd_e2e::{
    CipherState, Failure, Fingerprint, FrameOptions, KeyPair, Opener, PairingCode, PublicKey,
    Sealer, Session, Start, TAG_BYTES,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::num::NonZeroU64;
use support::{body, fixture, hex, key32, str_of, to_hex};

struct Keys {
    browser: KeyPair,
    daemon: KeyPair,
    browser_e: KeyPair,
    daemon_e: KeyPair,
}

fn keys(fixture: &Value) -> Keys {
    let pair = |name: &str| KeyPair::from_secret(&key32(str_of(&fixture["keys"], name)));
    Keys {
        browser: pair("browser"),
        daemon: pair("daemon"),
        browser_e: pair("browserE"),
        daemon_e: pair("daemonE"),
    }
}

fn start<'a>(local: &'a KeyPair, prologue: &'a [u8], e: &'a KeyPair) -> Start<'a> {
    Start {
        local,
        prologue,
        fixed_ephemeral: Some(e),
    }
}

fn message(vector: &Value, at: usize) -> (Vec<u8>, Vec<u8>) {
    let m = &vector["messages"][at];
    (hex(str_of(m, "payload")), hex(str_of(m, "ciphertext")))
}

/// The recorded `IK` handshake replayed by this crate: every message byte for byte.
fn ik_sessions(fixture: &Value) -> (Session, Session) {
    let (k, ik) = (keys(fixture), &fixture["ik"]);
    let prologue = Header::Open.prologue();
    assert_eq!(prologue, hex(str_of(ik, "prologue")));
    let (p1, m1) = message(ik, 0);
    let (p2, m2) = message(ik, 1);
    let browser = start(&k.browser, &prologue, &k.browser_e);
    let (waiting, first) = IkInitiator::new(browser, &k.daemon.public())
        .unwrap()
        .write_first(&p1)
        .unwrap();
    assert_eq!(first, m1, "IK message 1");
    let daemon = start(&k.daemon, &prologue, &k.daemon_e);
    let (answering, said) = IkResponder::new(daemon).unwrap().read_first(&m1).unwrap();
    assert_eq!(
        (said, answering.remote_static().unwrap()),
        (p1, k.browser.public())
    );
    let (daemon_session, answer) = answering.write_answer(&p2).unwrap();
    assert_eq!(answer, m2, "IK message 2");
    let (browser_session, _) = waiting.read_answer(&m2).unwrap();
    (browser_session, daemon_session)
}

/// The recorded `XXpsk3` pairing replayed, from the code to the third message.
fn xx_sessions(fixture: &Value) -> (Session, Session) {
    let (k, xx) = (keys(fixture), &fixture["xxpsk3"]);
    let pairing = PairingCode::parse(str_of(xx, "code")).unwrap().keys();
    let header = Header::Pair(pairing.nameplate);
    assert_eq!(header.bytes(), hex(str_of(xx, "header")));
    let prologue = header.prologue();
    let [(_, m1), (_, m2), (p3, m3)] = [0, 1, 2].map(|at| message(xx, at));
    let (waiting, one) = XxInitiator::new(start(&k.browser, &prologue, &k.browser_e), &pairing.psk)
        .unwrap()
        .write_first(b"")
        .unwrap();
    assert_eq!(one, m1, "XXpsk3 message 1");
    // The daemon reads the first frame as the relay hands it over.
    let frame = header.frame(&one);
    let opening = Opening::read(&frame).unwrap();
    assert_eq!(opening.header, header);
    let (answering, _) = XxResponder::new(start(&k.daemon, &prologue, &k.daemon_e), &pairing.psk)
        .unwrap()
        .read_first(opening.message)
        .unwrap();
    let (awaiting, two) = answering.write_second(b"").unwrap();
    assert_eq!(two, m2, "XXpsk3 message 2");
    let (confirming, _) = waiting.read_second(&two).unwrap();
    assert_eq!(confirming.remote_static().unwrap(), k.daemon.public());
    let (browser_session, three) = confirming.write_third(&p3).unwrap();
    assert_eq!(three, m3, "XXpsk3 message 3");
    let (daemon_session, hello) = awaiting.read_third(&three).unwrap();
    assert_eq!(
        (hello, daemon_session.remote_static()),
        (p3, k.browser.public())
    );
    (browser_session, daemon_session)
}

fn spec_body(frame: &Value) -> Vec<u8> {
    let n = usize::try_from(frame["n"].as_u64().unwrap()).unwrap();
    let seed = u32::try_from(frame["seed"].as_u64().unwrap()).unwrap();
    let bytes = body(n, frame["compressible"].as_bool().unwrap(), seed);
    assert_eq!(
        to_hex(&Sha256::digest(&bytes)),
        str_of(frame, "sha256"),
        "body"
    );
    bytes
}

/// Recorded frames open here; uncompressed ones seal to the same bytes, compressed ones to frames
/// as small or smaller that open the same (`miniz_oxide`'s deflate, not zlib's).
fn frames_interoperate(vector: &Value, make: fn(&Value) -> (Session, Session)) {
    let fixture = fixture();
    let (browser, daemon) = make(&fixture);
    assert_eq!(browser.handshake_hash(), daemon.handshake_hash());
    assert_eq!(
        to_hex(browser.handshake_hash()),
        str_of(vector, "handshake_hash")
    );
    let (mut b_seal, mut b_open) = browser.into_channel(FrameOptions::default()).split();
    let (mut d_seal, mut d_open) = daemon.into_channel(FrameOptions::default()).split();
    // A second, identical pair of sessions opens what this crate seals.
    let (rust_browser, rust_daemon) = make(&fixture);
    let (_, mut own_browser) = rust_browser.into_channel(FrameOptions::default()).split();
    let (_, mut own_daemon) = rust_daemon.into_channel(FrameOptions::default()).split();
    for frame in vector["frames"].as_array().unwrap() {
        let bytes = spec_body(frame);
        let recorded = hex(str_of(frame, "frame"));
        let from_browser = str_of(frame, "from") == "browser";
        let (sealer, opener, own): (&mut Sealer, &mut Opener, &mut Opener) = if from_browser {
            (&mut b_seal, &mut d_open, &mut own_daemon)
        } else {
            (&mut d_seal, &mut b_open, &mut own_browser)
        };
        assert_eq!(
            &*opener.open(recorded.clone()).unwrap(),
            &bytes[..],
            "a recorded frame"
        );
        let ours = sealer.seal(&bytes).unwrap();
        if recorded.len() == 1 + bytes.len() + TAG_BYTES {
            assert_eq!(ours, recorded, "an uncompressed frame, byte for byte");
        } else {
            assert!(
                ours.len() < 1 + bytes.len() + TAG_BYTES,
                "compressed here too"
            );
        }
        assert_eq!(&*own.open(ours).unwrap(), &bytes[..]);
    }
}

#[test]
fn ik_handshake_and_frames_are_the_ts_package_s() {
    let fixture = fixture();
    frames_interoperate(&fixture["ik"], ik_sessions);
}

#[test]
fn xxpsk3_pairing_and_frames_are_the_ts_package_s() {
    let fixture = fixture();
    frames_interoperate(&fixture["xxpsk3"], xx_sessions);
}

#[test]
fn rekey_every_3_matches_byte_for_byte() {
    let fixture = fixture();
    let rekey = &fixture["rekey"];
    let key = key32(str_of(rekey, "key"));
    let every = NonZeroU64::new(rekey["every"].as_u64().unwrap()).unwrap();
    let options = FrameOptions::default().with_rekey_every(every);
    let mut sealer = Sealer::new(CipherState::new(&key), options);
    let mut opener = Opener::new(CipherState::new(&key), options);
    for (at, frame) in rekey["frames"].as_array().unwrap().iter().enumerate() {
        let frame = hex(frame.as_str().unwrap());
        let text = format!("message {at}");
        assert_eq!(sealer.seal(text.as_bytes()).unwrap(), frame, "frame {at}");
        assert_eq!(&*opener.open(frame).unwrap(), text.as_bytes());
    }
}

#[test]
fn every_plaintext_a_peer_could_send_gets_the_ts_verdict() {
    let fixture = fixture();
    let decode = &fixture["decode"];
    let key = key32(str_of(decode, "key"));
    for case in decode["cases"].as_array().unwrap() {
        let name = str_of(case, "name");
        let limit = usize::try_from(case["limit"].as_u64().unwrap()).unwrap();
        let mut sealed = hex(str_of(case, "plaintext"));
        CipherState::new(&key).encrypt(&mut sealed).unwrap();
        assert_eq!(sealed, hex(str_of(case, "frame")), "{name}: sealed");
        let options = FrameOptions::default().with_max_body_bytes(limit);
        let opened = Opener::new(CipherState::new(&key), options).open(sealed);
        match (opened, case["body"].as_str(), case["reason"].as_str()) {
            (Ok(body), Some(expected), None) => assert_eq!(to_hex(&body), expected, "{name}"),
            (Err(error), None, Some(reason)) => {
                assert_eq!(error.failure().as_str(), reason, "{name}: {error}");
            }
            (got, body, reason) => panic!("{name}: got {got:?}, recorded {body:?} {reason:?}"),
        }
    }
}

#[test]
fn pairing_codes_read_and_derive_as_the_ts_package_s() {
    let fixture = fixture();
    let codes = &fixture["codes"];
    for case in codes["parsed"].as_array().unwrap() {
        let text = str_of(case, "text");
        let ours = PairingCode::parse(text).ok().map(|code| code.to_string());
        assert_eq!(ours.as_deref(), case["code"].as_str(), "{text:?}");
    }
    for case in codes["keys"].as_array().unwrap() {
        let keys = PairingCode::parse(str_of(case, "code")).unwrap().keys();
        assert_eq!(keys.nameplate.to_string(), str_of(case, "nameplate"));
        assert_eq!(to_hex(keys.psk.as_bytes()), str_of(case, "psk"));
    }
}

#[test]
fn public_keys_and_fingerprints_are_the_ts_package_s() {
    let fixture = fixture();
    for case in fixture["identities"].as_array().unwrap() {
        let pair = KeyPair::from_secret(&key32(str_of(case, "secret")));
        assert_eq!(to_hex(pair.public().as_bytes()), str_of(case, "public"));
        let print = Fingerprint::of(&pair.public()).to_string();
        assert_eq!(print, str_of(case, "fingerprint"));
    }
}

#[test]
fn a_pinned_low_order_key_is_refused_as_webcrypto_refuses_it() {
    let fixture = fixture();
    let browser = KeyPair::from_secret(&[0x11; 32]);
    let prologue = Header::Open.prologue();
    let refused = IkInitiator::new(
        Start::new(&browser, &prologue),
        &PublicKey::from_bytes([0; 32]),
    )
    .unwrap()
    .write_first(b"")
    .err()
    .unwrap();
    assert_eq!(refused.failure(), Failure::Key);
    assert_eq!(
        str_of(&fixture["low_order"], "pinned_zero"),
        Failure::Key.as_str()
    );
}

/// What this crate seals after the recorded `IK` handshake: the file the browser's side must open.
#[test]
fn rust_frames_are_the_ones_the_ts_package_opened() {
    let fixture = fixture();
    let (browser, daemon) = ik_sessions(&fixture);
    let (mut b, mut d) = (
        browser.into_channel(FrameOptions::default()),
        daemon.into_channel(FrameOptions::default()),
    );
    let mut frames = Vec::new();
    for frame in fixture["ik"]["frames"].as_array().unwrap() {
        let from = str_of(frame, "from");
        let sender = if from == "browser" { &mut b } else { &mut d };
        let sealed = sender.seal(&spec_body(frame)).unwrap();
        frames.push(serde_json::json!({
            "from": from, "n": frame["n"], "compressible": frame["compressible"],
            "seed": frame["seed"], "frame": to_hex(&sealed),
        }));
    }
    let made = serde_json::json!({ "frames": frames });
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/rust-frames.json"
    );
    if std::env::var_os("LOCALIXD_E2E_RECORD").is_some() {
        std::fs::write(path, serde_json::to_string_pretty(&made).unwrap() + "\n").unwrap();
    }
    // Compared as JSON, so the repository's formatter may lay the file out its own way.
    let recorded: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(
        recorded == made,
        "this crate seals other frames than `rust-frames.json` holds: record them \
         (LOCALIXD_E2E_RECORD=1) only for a reviewed change to sealing (fixtures/README.md)"
    );
}
