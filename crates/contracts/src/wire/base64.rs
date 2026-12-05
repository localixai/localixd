//! Bytes the wire carries as base64 text, RFC 4648's standard alphabet with its padding: what
//! `files/write`'s `data` holds. It is parsed here, where every value of the wire is
//! (api-parse-dont-validate), so a text that parses is one the schema's pattern takes and one a
//! standard encoder writes: the bits a last group does not use are zero, so each bytes have one
//! text and a value read back is written as it was read. No vendor of the pure list (R2) decodes
//! base64, and it is a few lines.

use serde::{Deserialize, Serialize, Serializer};

/// The most characters a base64 text of the wire may have (S6): a message from a client is at
/// most 32 MiB, so no longer text can arrive, and this many characters decode to
/// [`BASE64_BYTES`].
pub const BASE64_CHARS: usize = 32 * 1024 * 1024;

/// The most bytes a base64 text of the wire decodes to: 24 MiB, three for every four of
/// [`BASE64_CHARS`]. In practice a little less, since the message also carries its other fields.
pub const BASE64_BYTES: usize = BASE64_CHARS / 4 * 3;

/// The 64 characters, in the order of the values they stand for.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Why a text is not base64 as the wire takes it. It never holds the text: a refused one may be
/// 32 MiB, and the reason is sent back to the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Base64Error {
    /// Longer than [`BASE64_CHARS`].
    #[error("not base64: longer than {BASE64_CHARS} characters")]
    TooLong,
    /// Its length is not a multiple of four (the padding is left out).
    #[error("not base64: the length is not a multiple of 4 (the `=` padding is required)")]
    Length,
    /// A character outside the standard alphabet, or `=` anywhere but the last two places.
    #[error("not base64: a character outside the standard alphabet at {0}")]
    Character(usize),
    /// The last group sets bits no byte uses: no encoder writes it.
    #[error("not base64: the last group sets bits past the last byte")]
    Bits,
}

/// Bytes, read from and written as base64 text. Its `Debug` says only how many bytes, so a
/// file's content never reaches a log (S7).
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Base64(Vec<u8>);

impl Base64 {
    /// Bytes to carry; the wire refuses them past [`BASE64_BYTES`].
    #[must_use]
    pub const fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    /// The bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The bytes, taken.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

impl std::fmt::Debug for Base64 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Base64({} bytes)", self.0.len())
    }
}

impl TryFrom<String> for Base64 {
    type Error = Base64Error;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        decode(&text).map(Self)
    }
}

impl Serialize for Base64 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode(&self.0))
    }
}

/// `bytes` as base64, padded.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let (b0, b1, b2) = match *chunk {
            [b0, b1, b2] => (b0, b1, b2),
            [b0, b1] => (b0, b1, 0),
            [b0] => (b0, 0, 0),
            _ => break, // `chunks(3)` never gives an empty or longer one
        };
        let sextets = [
            b0 >> 2,
            (b0 & 3) << 4 | b1 >> 4,
            (b1 & 15) << 2 | b2 >> 6,
            b2 & 63,
        ];
        for (at, sextet) in sextets.into_iter().enumerate() {
            let written = at <= chunk.len();
            out.push(char::from(if written {
                ALPHABET[usize::from(sextet)]
            } else {
                b'='
            }));
        }
    }
    out
}

/// The bytes `text` stands for, if it is base64 as an encoder writes it.
///
/// # Errors
/// [`Base64Error`] says why it is not.
pub fn decode(text: &str) -> Result<Vec<u8>, Base64Error> {
    let text = text.as_bytes();
    if text.len() > BASE64_CHARS {
        return Err(Base64Error::TooLong);
    }
    if !text.len().is_multiple_of(4) {
        return Err(Base64Error::Length);
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (groups, _) = text.as_chunks::<4>();
    for (index, group) in groups.iter().enumerate() {
        let last = (index + 1) * 4 == text.len();
        let padded = if last {
            group.iter().rev().take_while(|&&byte| byte == b'=').count()
        } else {
            0
        };
        let mut values = [0_u8; 4];
        for (at, &byte) in group.iter().enumerate().take(4 - padded.min(2)) {
            values[at] = value(byte).ok_or(Base64Error::Character(index * 4 + at))?;
        }
        let [v0, v1, v2, v3] = values;
        let bytes = [
            v0 << 2 | v1 >> 4,
            (v1 & 15) << 4 | v2 >> 2,
            (v2 & 3) << 6 | v3,
        ];
        let unused = match padded {
            0 => 0,
            1 => v2 & 3,
            _ => v1 & 15,
        };
        if unused != 0 {
            return Err(Base64Error::Bits);
        }
        out.extend_from_slice(&bytes[..3 - padded.min(2)]);
    }
    Ok(out)
}

/// The value a character of the alphabet stands for.
const fn value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
