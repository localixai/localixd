//! The Noise vectors (`fixtures/noise-vectors.json`, cacophony's, for the two protocols spoken)
//! run through snow: every handshake and transport message must be byte for byte the recorded
//! ciphertext, and the handshake hash the recorded one (V4). This is the evidence that snow
//! speaks the same Noise as any other implementation of these two protocols, the browser's too.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    reason = "test code: a broken fixture is the test's failure (clippy.toml allows this in #[test] fns only)"
)]
use localixd_e2e::Pattern;
use serde_json::Value;
use snow::{Builder, HandshakeState, TransportState};

fn hex(text: &str) -> Vec<u8> {
    assert!(text.len().is_multiple_of(2), "odd hex: {text}");
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2).unwrap(), 16).unwrap())
        .collect()
}

fn field(vector: &Value, name: &str) -> Vec<u8> {
    hex(vector[name]
        .as_str()
        .unwrap_or_else(|| panic!("{name} missing")))
}

fn vectors() -> Vec<Value> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/noise-vectors.json"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let file: Value = serde_json::from_str(&text).unwrap();
    file["vectors"].as_array().unwrap().clone()
}

fn side(vector: &Value, pattern: Pattern, initiator: bool) -> HandshakeState {
    let who = if initiator { "init" } else { "resp" };
    let prologue = field(vector, &format!("{who}_prologue"));
    let static_key = field(vector, &format!("{who}_static"));
    let ephemeral = field(vector, &format!("{who}_ephemeral"));
    let remote = vector[format!("{who}_remote_static")].as_str().map(hex);
    let psks: Vec<[u8; 32]> =
        vector[format!("{who}_psks")]
            .as_array()
            .map_or_else(Vec::new, |all| {
                all.iter()
                    .map(|psk| hex(psk.as_str().unwrap()).try_into().unwrap())
                    .collect()
            });
    let mut builder = Builder::new(pattern.params().unwrap())
        .prologue(&prologue)
        .unwrap()
        .local_private_key(&static_key)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&ephemeral);
    if let Some(remote) = remote.as_deref() {
        builder = builder.remote_public_key(remote).unwrap();
    }
    for psk in &psks {
        builder = builder.psk(3, psk).unwrap();
    }
    if initiator {
        builder.build_initiator().unwrap()
    } else {
        builder.build_responder().unwrap()
    }
}

/// Sends one message from `from` to `to` and checks it against the recording.
fn handshake_step(from: &mut HandshakeState, to: &mut HandshakeState, message: &Value) {
    let payload = hex(message["payload"].as_str().unwrap());
    let expected = hex(message["ciphertext"].as_str().unwrap());
    let mut wire = vec![0_u8; 65_535];
    let written = from.write_message(&payload, &mut wire).unwrap();
    assert_eq!(wire[..written], expected[..], "handshake ciphertext");
    let mut read = vec![0_u8; 65_535];
    let got = to.read_message(&wire[..written], &mut read).unwrap();
    assert_eq!(read[..got], payload[..], "handshake payload");
}

fn transport_step(from: &mut TransportState, to: &mut TransportState, message: &Value) {
    let payload = hex(message["payload"].as_str().unwrap());
    let expected = hex(message["ciphertext"].as_str().unwrap());
    let mut wire = vec![0_u8; 65_535];
    let written = from.write_message(&payload, &mut wire).unwrap();
    assert_eq!(wire[..written], expected[..], "transport ciphertext");
    let mut read = vec![0_u8; 65_535];
    let got = to.read_message(&wire[..written], &mut read).unwrap();
    assert_eq!(read[..got], payload[..], "transport payload");
}

fn run(pattern: Pattern, handshake_messages: usize) {
    let vector = vectors()
        .into_iter()
        .find(|vector| vector["protocol_name"] == pattern.name())
        .unwrap_or_else(|| panic!("no vector for {}", pattern.name()));
    let mut initiator = side(&vector, pattern, true);
    let mut responder = side(&vector, pattern, false);
    let messages = vector["messages"].as_array().unwrap();
    for (at, message) in messages.iter().take(handshake_messages).enumerate() {
        if at % 2 == 0 {
            handshake_step(&mut initiator, &mut responder, message);
        } else {
            handshake_step(&mut responder, &mut initiator, message);
        }
    }
    assert_eq!(
        initiator.get_handshake_hash(),
        field(&vector, "handshake_hash")
    );
    let mut initiator = initiator.into_transport_mode().unwrap();
    let mut responder = responder.into_transport_mode().unwrap();
    for (at, message) in messages.iter().enumerate().skip(handshake_messages) {
        if at % 2 == 0 {
            transport_step(&mut initiator, &mut responder, message);
        } else {
            transport_step(&mut responder, &mut initiator, message);
        }
    }
}

#[test]
fn ik_matches_the_recorded_vector_byte_for_byte() {
    run(Pattern::Ik, 2);
}

#[test]
fn xxpsk3_matches_the_recorded_vector_byte_for_byte() {
    run(Pattern::XxPsk3, 3);
}
