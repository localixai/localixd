//! A browser's key as `devices.json` keeps it: its 32 bytes in hex, known by their SHA-256 in
//! hex, and its fingerprint as the browser shows it.

use std::fmt::Write as _;

use localixd_e2e::{Fingerprint, PublicKey};
use sha2::{Digest, Sha256};

/// Bytes as lower-case hex.
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing to a `String` does not fail.
        let _written = write!(text, "{byte:02x}");
    }
    text
}

/// 32 bytes from 64 hex characters; none for any other text.
pub(crate) fn decode32(text: &str) -> Option<[u8; 32]> {
    let digits = text.as_bytes();
    if digits.len() != 64 {
        return None;
    }
    let digit = |at: u8| {
        char::from(at)
            .to_digit(16)
            .and_then(|value| u8::try_from(value).ok())
    };
    let mut bytes = [0_u8; 32];
    let (pairs, _none) = digits.as_chunks::<2>();
    for (byte, &[high, low]) in bytes.iter_mut().zip(pairs) {
        *byte = digit(high)? << 4 | digit(low)?;
    }
    Some(bytes)
}

/// A browser's key as `devices.json` keys it: the SHA-256 of its 32 bytes, hex.
pub(crate) fn key_hash(public_key: &[u8; 32]) -> String {
    encode(&Sha256::digest(public_key))
}

/// A browser's key fingerprint from its hex, as the browser shows it.
pub(super) fn fingerprint(public_hex: &str) -> Option<String> {
    let key = PublicKey::from_bytes(decode32(public_hex)?);
    Some(Fingerprint::of(&key).to_string())
}
