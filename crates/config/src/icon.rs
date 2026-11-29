//! Whether a harness icon is a standalone SVG that can do nothing but draw (S5): what a client
//! shows beside a harness's name comes from a file anyone could have written. Clients draw icons as
//! images anyway, where no script runs; this refuses what would matter if one ever drew it inline.
//!
//! Each check is a regular expression read by hand, with its exact backtracking: `\s` is
//! JavaScript's whitespace, `\w` and the `i` flag are ASCII, the first match is the leftmost (and
//! among alternatives at one place, the first listed). The words of a refusal are fixed: a person
//! reads them in the error.

/// At most 16 KiB, as the icon's UTF-8 bytes.
pub const ICON_MAX_BYTES: usize = 16 * 1024;

/// Why an icon is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IconProblem {
    /// Over [`ICON_MAX_BYTES`].
    #[error("is larger than 16 KiB")]
    TooLarge,
    /// Not an `<svg` element after whitespace and an XML prolog.
    #[error("does not start with <svg")]
    NotSvg,
    /// An element that runs code, carries styles or embeds a document, as it is written.
    #[error("holds a <{0}> element")]
    Element(String),
    /// An event attribute, as it is written.
    #[error("holds an event attribute ({0})")]
    Event(String),
    /// A `javascript:` address.
    #[error("holds a javascript: address")]
    Javascript,
    /// A document type or entities.
    #[error("declares a document type or entities")]
    Doctype,
    /// `url()` to something other than a fragment.
    #[error("holds url() to something other than a #fragment")]
    OutsideUrl,
    /// An `@import`.
    #[error("holds an @import")]
    Import,
    /// An `href` (by its written name) to something other than a fragment.
    #[error("holds {0} to something other than a #fragment")]
    Href(String),
}

/// JavaScript's `\s`.
fn js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `\w` without the `u` flag.
fn word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether `text` holds `needle` at `at`, ASCII case aside.
fn at_word(text: &str, at: usize, needle: &str) -> bool {
    text.get(at..at + needle.len())
        .is_some_and(|found| found.eq_ignore_ascii_case(needle))
}

/// Whether `text` holds `needle` anywhere, ASCII case aside.
fn holds(text: &str, needle: &str) -> bool {
    (0..text.len()).any(|at| at_word(text, at, needle))
}

/// `text` after its leading JavaScript whitespace.
fn skip_space(text: &str) -> &str {
    text.trim_start_matches(js_space)
}

/// `/^\s*(?:<\?xml\b[\s\S]*?\?>\s*)?<svg[\s/>]/i`
fn starts_as_svg(icon: &str) -> bool {
    let svg_at = |rest: &str| {
        at_word(rest, 0, "<svg")
            && rest
                .get(4..)
                .and_then(|after| after.chars().next())
                .is_some_and(|c| js_space(c) || c == '/' || c == '>')
    };
    let rest = skip_space(icon);
    if svg_at(rest) {
        return true;
    }
    let prolog = at_word(rest, 0, "<?xml") && !rest.as_bytes().get(5).copied().is_some_and(word);
    // The lazy body may end at any `?>`: each is tried in turn, as the regex backtracks.
    prolog
        && rest
            .match_indices("?>")
            .filter(|(at, _)| *at >= 5)
            .any(|(at, _)| {
                rest.get(at + 2..)
                    .is_some_and(|after| svg_at(skip_space(after)))
            })
}

/// `/<(script|foreignObject|style|iframe|object|embed)\b/i`, the element as written.
fn element(icon: &str) -> Option<String> {
    const NAMES: [&str; 6] = [
        "script",
        "foreignObject",
        "style",
        "iframe",
        "object",
        "embed",
    ];
    icon.match_indices('<').find_map(|(at, _)| {
        NAMES.iter().find_map(|name| {
            let end = at + 1 + name.len();
            let bounded = !icon.as_bytes().get(end).copied().is_some_and(word);
            (at_word(icon, at + 1, name) && bounded)
                .then(|| icon.get(at + 1..end).map(str::to_owned))
                .flatten()
        })
    })
}

/// The places a `(?:^|[\s"'/])` group lets an attribute's name start, from `from` on: the start
/// of the text, or just after a separator.
fn name_starts(text: &str, from: usize) -> impl Iterator<Item = usize> + '_ {
    let first = (from == 0).then_some(0);
    let after_separator = text
        .char_indices()
        .filter(move |(at, c)| *at >= from && (js_space(*c) || matches!(c, '"' | '\'' | '/')))
        .map(|(at, c)| at + c.len_utf8());
    first.into_iter().chain(after_separator)
}

/// `/(?:^|[\s"'/])(on[\w.:-]*)\s*=/i`, the attribute as written.
fn event(icon: &str) -> Option<String> {
    name_starts(icon, 0).find_map(|start| {
        if !at_word(icon, start, "on") {
            return None;
        }
        let rest = icon.get(start + 2..)?;
        let length = rest
            .bytes()
            .take_while(|byte| word(*byte) || matches!(byte, b'.' | b':' | b'-'))
            .count();
        let after = skip_space(rest.get(length..)?);
        after
            .starts_with('=')
            .then(|| icon.get(start..start + 2 + length).map(str::to_owned))
            .flatten()
    })
}

/// `/url\(\s*(?!['"]?#)/i`: a `url(` whose whitespace can end before anything but a fragment.
fn outside_url(icon: &str) -> bool {
    (0..icon.len()).any(|at| {
        if !at_word(icon, at, "url(") {
            return false;
        }
        let Some(rest) = icon.get(at + 4..) else {
            return false;
        };
        let after = skip_space(rest);
        // Backtracking the whitespace leaves the lookahead on a space, which is no fragment.
        let fragment =
            after.starts_with('#') || after.starts_with("'#") || after.starts_with("\"#");
        after.len() < rest.len() || !fragment
    })
}

/// One `href` with the value it is given: where the match ended, its name and its value.
fn href_at(icon: &str, start: usize) -> Option<(usize, &str, &str)> {
    let rest = icon.get(start..)?;
    let prefix = rest
        .bytes()
        .take_while(|byte| word(*byte) || matches!(byte, b'.' | b'-'))
        .count();
    let named = if prefix > 0 && rest.as_bytes().get(prefix) == Some(&b':') {
        Some(prefix + 1).filter(|at| at_word(rest, *at, "href"))
    } else {
        None
    };
    let name_end = named.or_else(|| at_word(rest, 0, "href").then_some(0))? + 4;
    let after_name = rest.get(name_end..)?;
    let spaced = skip_space(after_name);
    let value_start = skip_space(spaced.strip_prefix('=')?);
    let value_at = rest.len() - value_start.len();
    let (value, length) = quoted(value_start, '"')
        .or_else(|| quoted(value_start, '\''))
        .unwrap_or_else(|| {
            let bare = value_start
                .find(|c: char| js_space(c) || c == '>')
                .unwrap_or(value_start.len());
            (value_start.get(..bare).unwrap_or_default(), bare)
        });
    Some((start + value_at + length, rest.get(..name_end)?, value))
}

/// A value in `quote`s and the length it takes with them, when it is closed.
fn quoted(text: &str, quote: char) -> Option<(&str, usize)> {
    let inner = text.strip_prefix(quote)?;
    let close = inner.find(quote)?;
    Some((inner.get(..close)?, close + 2))
}

/// `^#[\w.:-]+$`
fn local(target: &str) -> bool {
    target.strip_prefix('#').is_some_and(|name| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| word(byte) || matches!(byte, b'.' | b':' | b'-'))
    })
}

/// The first `href` to something other than a fragment, as the global regex finds them.
fn outside_href(icon: &str) -> Option<String> {
    let mut from = 0;
    loop {
        let (end, name, value) = name_starts(icon, from).find_map(|at| href_at(icon, at))?;
        if !local(value.trim_matches(js_space)) {
            return Some(name.to_owned());
        }
        from = end;
    }
}

/// Why `icon` is refused, or `Ok` when it is a plain drawing.
///
/// # Errors
/// The first [`IconProblem`] it has, in the order of the checks below.
pub fn check_icon(icon: &str) -> Result<(), IconProblem> {
    if icon.len() > ICON_MAX_BYTES {
        return Err(IconProblem::TooLarge);
    }
    if !starts_as_svg(icon) {
        return Err(IconProblem::NotSvg);
    }
    if let Some(name) = element(icon) {
        return Err(IconProblem::Element(name));
    }
    if let Some(name) = event(icon) {
        return Err(IconProblem::Event(name));
    }
    if holds(icon, "javascript:") {
        return Err(IconProblem::Javascript);
    }
    if holds(icon, "<!DOCTYPE") || holds(icon, "<!ENTITY") {
        return Err(IconProblem::Doctype);
    }
    if outside_url(icon) {
        return Err(IconProblem::OutsideUrl);
    }
    if holds(icon, "@import") {
        return Err(IconProblem::Import);
    }
    outside_href(icon).map_or(Ok(()), |name| Err(IconProblem::Href(name)))
}
