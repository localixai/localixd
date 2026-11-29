//! Strings measured and ordered as JavaScript does (UTF-16 code units), so a ranking, a sort or a
//! position means the same to a JavaScript client for any name, not only ASCII ones. ASCII text,
//! nearly every path, takes the byte fast path: there a byte is a code unit.

use std::cmp::Ordering;

/// What JavaScript's `length` says of `text`.
pub(crate) fn len16(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.encode_utf16().count()
    }
}

/// The UTF-16 index of the byte offset `at` (a char boundary) in `text`.
pub(crate) fn index16(text: &str, at: usize) -> usize {
    text.get(..at).map_or(0, len16)
}

/// JavaScript's `a < b` order: code units compared in turn. It differs from Rust's (code
/// points) only between a character past U+FFFF and one in U+E000..=U+FFFF.
pub(crate) fn cmp16(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        a.cmp(b)
    } else {
        a.encode_utf16().cmp(b.encode_utf16())
    }
}

/// JavaScript's `String.prototype.trim`: white space and line terminators at both ends (the
/// byte order mark too; NEL, U+0085, is not one in JavaScript).
pub(crate) fn trim_js(text: &str) -> &str {
    text.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

/// JavaScript's `toLowerCase` into `into` (cleared first), so a scan of many paths reuses one
/// buffer: ASCII by bytes, anything else by `str::to_lowercase`, which keeps the final sigma
/// rule JavaScript has.
pub(crate) fn lower_into(text: &str, into: &mut String) {
    into.clear();
    if text.is_ascii() {
        into.extend(text.chars().map(|c| c.to_ascii_lowercase()));
    } else {
        into.push_str(&text.to_lowercase());
    }
}
