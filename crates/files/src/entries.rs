//! A folder's entries as `files/list` answers them: at most
//! [`LIST_ENTRIES`], folders first, then by name as a person reads them (`a2` before `a10`, case
//! not counted). Reading them is `localixd-fs`'s (`lstat` of each, a link listed as a link and
//! never followed, S2).
//!
//! The order meant is `Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })`'s,
//! ICU's root collation, as a JavaScript client sorts. [`natural`] keeps what decides real
//! listings: digit runs by
//! value, case ignored, and ICU's classes (spaces and punctuation, then digits, then letters and
//! everything else). Within punctuation it orders by code point, where ICU has a table of its
//! own, and it does not fold accents (`é` is not `e`): names that differ only so may sort apart
//! from ICU's order.

use std::cmp::Ordering;
use std::iter::Peekable;
use std::str::Chars;

use localixd_contracts::ext::files::{FileEntry, FileKind, LIST_ENTRIES};

/// Where a character sorts before its code point decides: ICU's primary groups, coarsely.
fn class(c: char) -> u8 {
    if c.is_whitespace() || (c.is_ascii() && (c.is_ascii_punctuation() || c.is_ascii_control())) {
        0
    } else if c.is_ascii_digit() {
        1
    } else {
        2
    }
}

/// A run of ASCII digits read from `chars`, its leading zeros dropped.
fn digits(chars: &mut Peekable<Chars<'_>>, into: &mut String) {
    into.clear();
    while let Some(&c) = chars.peek().filter(|c| c.is_ascii_digit()) {
        if !(into.is_empty() && c == '0') {
            into.push(c);
        }
        chars.next();
    }
}

/// Two names in the order a person reads them: digit runs by value, case ignored.
#[must_use]
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a.chars().peekable(), b.chars().peekable());
    let (mut run_a, mut run_b) = (String::new(), String::new());
    loop {
        let (Some(&x), Some(&y)) = (left.peek(), right.peek()) else {
            return left.peek().is_some().cmp(&right.peek().is_some());
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            digits(&mut left, &mut run_a);
            digits(&mut right, &mut run_b);
            let by_value = run_a
                .len()
                .cmp(&run_b.len())
                .then_with(|| run_a.cmp(&run_b));
            if by_value != Ordering::Equal {
                return by_value;
            }
            continue;
        }
        let by_class = class(x).cmp(&class(y));
        if by_class != Ordering::Equal {
            return by_class;
        }
        let by_char = x.to_lowercase().cmp(y.to_lowercase());
        if by_char != Ordering::Equal {
            return by_char;
        }
        left.next();
        right.next();
    }
}

/// Folders first, then [`natural`]; entries that compare equal keep the order they came in.
pub fn order(entries: &mut [FileEntry]) {
    entries.sort_by(|a, b| {
        let folder = |entry: &FileEntry| entry.kind == FileKind::Dir;
        folder(b)
            .cmp(&folder(a))
            .then_with(|| natural(&a.name, &b.name))
    });
}

/// How many of a folder's `found` names are listed, and whether the list is cut.
#[must_use]
pub fn kept(found: usize) -> (usize, bool) {
    (found.min(LIST_ENTRIES), found > LIST_ENTRIES)
}
