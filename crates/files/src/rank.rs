//! Names ranked for a query: a whole name first, then a
//! name's start, then inside a name, then anywhere in the path, then the query's letters in
//! order; the best first, then the shorter, then by path. Lengths, positions and the last tie are
//! JavaScript's (UTF-16), so the order is the same for every name, not only ASCII ones.

use std::cmp::Ordering;
use std::collections::HashSet;

use localixd_contracts::ext::files::{MatchKind, SearchMatch};

use crate::units::{cmp16, index16, len16, lower_into, trim_js};

/// How well `lower` (a path, lowercased) matches `query` (trimmed, lowercased); higher better.
fn score_of(lower: &str, query: &str) -> Option<i64> {
    if query.is_empty() {
        return Some(0);
    }
    let name = lower.rsplit_once('/').map_or(lower, |(_, name)| name);
    if query.contains('/') {
        if lower.ends_with(query) {
            return Some(900);
        }
        return match lower.find(query) {
            Some(at) => Some(500 - capped(index16(lower, at), 99)),
            None => subsequence(lower, query),
        };
    }
    if name == query {
        return Some(1000);
    }
    if name.starts_with(query) {
        return Some(800);
    }
    if let Some(at) = name.find(query) {
        return Some(600 - capped(index16(name, at), 99));
    }
    if lower.contains(query) {
        return Some(400);
    }
    subsequence(name, query).or_else(|| subsequence(lower, query))
}

/// `value` as a score term, at most `most`.
fn capped(value: usize, most: i64) -> i64 {
    i64::try_from(value).map_or(most, |value| value.min(most))
}

/// The query's characters in order somewhere in `text` (`fbr` in `foo/bar.rs`): a weak match,
/// weaker the more they are spread out. Counted so: each search starts one code unit
/// past the last find, and the spread subtracts the query's UTF-16 length.
fn subsequence(text: &str, query: &str) -> Option<i64> {
    let mut from = 0_usize;
    let mut at16 = 0_usize;
    let mut first16: Option<usize> = None;
    for wanted in query.chars() {
        let found = text.get(from..)?.find(wanted)?.checked_add(from)?;
        let found16 = index16(text, found);
        first16.get_or_insert(found16);
        at16 = found16.saturating_add(1);
        from = found.saturating_add(wanted.len_utf8());
    }
    let spread = i64::try_from(at16).ok()?
        - i64::try_from(first16.unwrap_or(0)).ok()?
        - i64::try_from(len16(query)).ok()?;
    Some(200 - spread.min(199))
}

struct Scored<'a> {
    path: &'a str,
    kind: MatchKind,
    score: i64,
}

/// The best first, then the shorter, then by path (JavaScript's string order).
fn better(a: &Scored<'_>, b: &Scored<'_>) -> Ordering {
    b.score
        .cmp(&a.score)
        .then_with(|| len16(a.path).cmp(&len16(b.path)))
        .then_with(|| cmp16(a.path, b.path))
}

/// The best `limit` of the paths for the query: files, and the folders they are in, each scored
/// by its own path. Only the best `limit` are sorted (the order is total, so the answer is the
/// one a sort of all and a cut would give).
#[must_use]
pub fn rank<'a, S: AsRef<str>>(files: &'a [S], query: &str, limit: usize) -> Vec<SearchMatch> {
    let mut wanted = String::with_capacity(query.len());
    lower_into(trim_js(query), &mut wanted);
    let mut lower = String::with_capacity(256);
    let mut scored: Vec<Scored<'a>> = Vec::with_capacity(files.len().min(4096));
    let mut folders: HashSet<&'a str> = HashSet::with_capacity(files.len().min(4096));
    let mut consider = |path: &'a str, kind: MatchKind, scored: &mut Vec<Scored<'a>>| {
        lower_into(path, &mut lower);
        if let Some(score) = score_of(&lower, &wanted) {
            scored.push(Scored { path, kind, score });
        }
    };
    for file in files {
        let file = file.as_ref();
        consider(file, MatchKind::File, &mut scored);
        let mut rest = file;
        while let Some((folder, _)) = rest.rsplit_once('/') {
            if folder.is_empty() || !folders.insert(folder) {
                break;
            }
            consider(folder, MatchKind::Dir, &mut scored);
            rest = folder;
        }
    }
    if limit < scored.len() {
        scored.select_nth_unstable_by(limit, better);
        scored.truncate(limit);
    }
    scored.sort_unstable_by(better);
    scored
        .into_iter()
        .map(|found| SearchMatch {
            path: found.path.to_owned(),
            kind: found.kind,
        })
        .collect()
}
