//! The codec against a model of it (V1): a bit-by-bit encoder and decoder written from RFC 4648's
//! words, slow and plain. The codec writes what the model writes, and takes a text exactly when
//! the model does, reading the same bytes from it.

use proptest::prelude::*;

use super::*;

/// The model's encoder: the bytes as one string of bits, cut into sixes (the last filled with
/// zeros), each one character, then `=` to a multiple of four.
fn model_encode(bytes: &[u8]) -> String {
    let bits: Vec<bool> = bytes
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |at| byte >> at & 1 == 1))
        .collect();
    let mut out = String::new();
    for six in bits.chunks(6) {
        let index = (0..6).fold(0_usize, |n, at| {
            n << 1 | usize::from(six.get(at) == Some(&true))
        });
        out.push(char::from(ALPHABET[index]));
    }
    while !out.len().is_multiple_of(4) {
        out.push('=');
    }
    out
}

/// The model's decoder: groups of four; `=` only as the last one or two characters of the text;
/// every other character in the alphabet; the bits past the last whole byte all zero.
fn model_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) || text.len() > BASE64_CHARS {
        return None;
    }
    let body = text.trim_end_matches('=');
    let padding = text.len() - body.len();
    if padding > 2 {
        return None;
    }
    let mut bits = Vec::new();
    for character in body.bytes() {
        let index = ALPHABET.iter().position(|&known| known == character)?;
        bits.extend((0..6).rev().map(|at| index >> at & 1 == 1));
    }
    let whole = bits.len() / 8 * 8;
    if bits[whole..].iter().any(|&bit| bit) {
        return None;
    }
    let bytes = bits[..whole]
        .chunks(8)
        .map(|byte| byte.iter().fold(0_u8, |n, &bit| n << 1 | u8::from(bit)))
        .collect();
    Some(bytes)
}

/// Characters a text is made of: the alphabet, the padding, and some it never holds.
const SOUP: &[u8] = b"AQgwBEIMcgk048+/=a_-. \n";

fn soup(length: usize) -> impl Strategy<Value = String> {
    proptest::collection::vec(proptest::sample::select(SOUP), 0..=length)
        .prop_map(|bytes| bytes.into_iter().map(char::from).collect())
}

#[test]
fn the_rfc_vectors() {
    for (bytes, text) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(encode(bytes.as_bytes()), text);
        assert_eq!(decode(text).as_deref(), Ok(bytes.as_bytes()));
    }
    assert_eq!(encode(&[0xfb, 0xff]), "+/8=");
}

#[test]
fn each_refusal_says_why_and_never_the_text() {
    assert_eq!(decode("Zg="), Err(Base64Error::Length));
    assert_eq!(decode("Zg"), Err(Base64Error::Length));
    assert_eq!(decode("Zm9v Zg=="), Err(Base64Error::Length));
    assert_eq!(decode("Zm9-"), Err(Base64Error::Character(3)));
    assert_eq!(decode("Z==="), Err(Base64Error::Character(1)));
    assert_eq!(decode("Zg==Zm9v"), Err(Base64Error::Character(2)));
    assert_eq!(decode("Zh=="), Err(Base64Error::Bits));
    assert_eq!(decode("Zm9="), Err(Base64Error::Bits));
    let long = "A".repeat(BASE64_CHARS + 4);
    assert_eq!(decode(&long), Err(Base64Error::TooLong));
    let said = Base64::try_from("Zm9-".to_owned()).unwrap_err().to_string();
    assert!(!said.contains("Zm9-"), "{said}");
    assert_eq!(BASE64_BYTES, 24 * 1024 * 1024);
}

#[test]
fn the_debug_says_how_many_bytes_never_which() {
    assert_eq!(
        format!("{:?}", Base64::new(b"secret".to_vec())),
        "Base64(6 bytes)"
    );
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(0xba5e_6400),
        ..ProptestConfig::default()
    })]

    /// The codec writes what the model writes, and reads it back to the same bytes.
    #[test]
    fn bytes_are_written_as_the_model_writes_them_and_read_back(
        bytes in proptest::collection::vec(any::<u8>(), 0..64)
    ) {
        let text = encode(&bytes);
        prop_assert_eq!(&text, &model_encode(&bytes));
        prop_assert_eq!(decode(&text), Ok(bytes));
    }

    /// Any text of the alphabet, the padding and others is taken exactly when the model takes
    /// it, with the same bytes; and a text taken is the one its bytes are written as.
    #[test]
    fn a_text_is_taken_exactly_when_the_model_takes_it(text in soup(16)) {
        let read = decode(&text).ok();
        prop_assert_eq!(&read, &model_decode(&text));
        if let Some(bytes) = read {
            prop_assert_eq!(encode(&bytes), text);
        }
    }

    /// A written text with one character changed: taken exactly when the model takes it.
    #[test]
    fn a_text_one_change_away_is_taken_as_the_model_takes_it(
        bytes in proptest::collection::vec(any::<u8>(), 1..24),
        at in any::<prop::sample::Index>(),
        with in proptest::sample::select(SOUP),
    ) {
        let mut text = encode(&bytes).into_bytes();
        let at = at.index(text.len());
        text[at] = with;
        let text = String::from_utf8(text).unwrap_or_default();
        prop_assert_eq!(decode(&text).ok(), model_decode(&text));
    }
}
