//! What the integration tests share: hex, the fixture, the test bodies, and finished sessions to
//! frame over.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test support: each test file uses part of it, and a broken fixture is a failure"
)]

use localixd_e2e::ik::{IkInitiator, IkResponder};
use localixd_e2e::{KeyPair, PublicKey, Session, Start, wire::Header};
use serde_json::Value;

pub(crate) fn hex(text: &str) -> Vec<u8> {
    assert!(text.len().is_multiple_of(2), "odd hex: {text}");
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2).unwrap(), 16).unwrap())
        .collect()
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            write!(out, "{byte:02x}").unwrap();
            out
        })
}

pub(crate) fn key32(text: &str) -> [u8; 32] {
    hex(text).try_into().unwrap()
}

pub(crate) fn fixture() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/interop.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

pub(crate) fn str_of<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name]
        .as_str()
        .unwrap_or_else(|| panic!("{name} missing"))
}

/// A test body: `n` bytes that deflate well (a JSON-RPC line
/// repeated) or not at all (xorshift32 from the seed).
pub(crate) fn body(n: usize, compressible: bool, seed: u32) -> Vec<u8> {
    if compressible {
        let text =
            format!(r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"n":{seed}}}}} "#);
        return text.bytes().cycle().take(n).collect();
    }
    let mut state = seed | 1;
    (0..n)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect()
}

/// A finished `IK` handshake between fresh keys: the browser's session and the daemon's.
pub(crate) fn ik_sessions() -> (Session, Session) {
    let (browser, daemon) = (KeyPair::generate().unwrap(), KeyPair::generate().unwrap());
    ik_between(&browser, &daemon, daemon.public())
}

pub(crate) fn ik_between(
    browser: &KeyPair,
    daemon: &KeyPair,
    pinned: PublicKey,
) -> (Session, Session) {
    let prologue = Header::Open.prologue();
    let (waiting, first) = IkInitiator::new(Start::new(browser, &prologue), &pinned)
        .unwrap()
        .write_first(b"initialize")
        .unwrap();
    let (answering, _) = IkResponder::new(Start::new(daemon, &prologue))
        .unwrap()
        .read_first(&first)
        .unwrap();
    let (daemon_session, answer) = answering.write_answer(b"").unwrap();
    let (browser_session, _) = waiting.read_answer(&answer).unwrap();
    (browser_session, daemon_session)
}
