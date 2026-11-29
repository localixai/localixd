//! Crockford's base 32: digits and letters without I, L, O and U, so a code read
//! aloud or typed from a screen has no look-alikes. Five bits a character, most significant first.

/// The alphabet, a character's value its index.
pub(crate) const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The first `N * 5` bits of `bytes`, written out. `N * 5` must not pass `bytes.len() * 8`; the
/// callers here give 60 of 64 and 80 of 256 bits.
pub(crate) fn encode<const N: usize>(bytes: &[u8]) -> [u8; N] {
    let mut out = [b'0'; N];
    for (at, char) in out.iter_mut().enumerate() {
        let mut value = 0_usize;
        for bit in at * 5..at * 5 + 5 {
            let byte = bytes.get(bit / 8).copied().unwrap_or(0);
            value = (value << 1) | usize::from((byte >> (7 - bit % 8)) & 1);
        }
        *char = ALPHABET.get(value).copied().unwrap_or(b'0');
    }
    out
}

/// JavaScript's `\s` outside U+2000 to U+200A: what `readCrockford` takes out of typed text,
/// besides hyphens.
const JS_SPACES: [char; 14] = [
    '\t', '\n', '\u{0B}', '\u{0C}', '\r', ' ', '\u{A0}', '\u{1680}', '\u{2028}', '\u{2029}',
    '\u{202F}', '\u{205F}', '\u{3000}', '\u{FEFF}',
];

fn js_space(char: char) -> bool {
    JS_SPACES.contains(&char) || ('\u{2000}'..='\u{200A}').contains(&char)
}

/// Typed text as `N` Crockford characters, as `readCrockford` reads it: hyphens and JavaScript's
/// whitespace dropped, the rest upper-cased as `toUpperCase` does (full Unicode case mapping, so
/// `ß` becomes `SS`), I and L read as 1 and O as 0. None when anything else is left or the length
/// is not `N`.
pub(crate) fn read<const N: usize>(text: &str) -> Option<[u8; N]> {
    let mut out = [0_u8; N];
    let mut length = 0;
    let upper = text
        .chars()
        .filter(|&char| char != '-' && !js_space(char))
        .flat_map(char::to_uppercase);
    for char in upper {
        let char = match char {
            'I' | 'L' => '1',
            'O' => '0',
            other => other,
        };
        let byte = u8::try_from(char).ok().filter(|b| ALPHABET.contains(b))?;
        *out.get_mut(length)? = byte;
        length += 1;
    }
    (length == N).then_some(out)
}

/// Groups of four, joined by hyphens: `XXXX-XXXX-XXXX`.
pub(crate) fn grouped(chars: &[u8], f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    for (at, group) in chars.chunks(4).enumerate() {
        if at > 0 {
            f.write_str("-")?;
        }
        for &char in group {
            write!(f, "{}", char::from(char))?;
        }
    }
    Ok(())
}
