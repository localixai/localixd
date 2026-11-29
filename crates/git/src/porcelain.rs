//! `git status --porcelain=v2 -z --branch` read: the branch
//! headers and every changed file, straight from the bytes git wrote.

use localixd_contracts::ext::git::{GitFile, GitState};
use localixd_contracts::wire::MAX_SAFE;

/// What each letter of a record's `XY` means, on its side; an unknown letter reads as modified.
fn state(letter: Option<&u8>) -> GitState {
    match letter.copied().unwrap_or(b'.') {
        b'.' => GitState::Unmodified,
        b'T' => GitState::TypeChanged,
        b'A' => GitState::Added,
        b'D' => GitState::Deleted,
        b'R' => GitState::Renamed,
        b'C' => GitState::Copied,
        b'U' => GitState::Conflicted,
        _ => GitState::Modified,
    }
}

/// The branch headers: `# branch.oid`, `.head`, `.upstream`, `.ab`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Branch {
    /// The branch checked out; none when detached.
    pub branch: Option<String>,
    /// The head's commit; none before the first.
    pub head: Option<String>,
    /// The branch's upstream.
    pub upstream: Option<String>,
    /// Commits ahead of the upstream.
    pub ahead: u64,
    /// Commits behind it.
    pub behind: u64,
}

/// `git status --porcelain=v2 -z` read: the headers and the changed files kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    /// The headers.
    pub branch: Branch,
    /// The files, in git's order, at most the cap.
    pub files: Vec<GitFile>,
    /// More files were kept than the cap.
    pub more: bool,
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `+2` or `-1` as a count: its digits, any sign dropped, at most `MAX_SAFE`; 0 when unreadable.
fn count(word: &[u8]) -> u64 {
    let digits = word
        .strip_prefix(b"+")
        .or_else(|| word.strip_prefix(b"-"))
        .unwrap_or(word);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return 0;
    }
    // Digits only, so the one failure left is a number past u64: as far as a count goes.
    std::str::from_utf8(digits)
        .ok()
        .and_then(|digits| digits.parse::<u64>().ok())
        .map_or(MAX_SAFE, |n| n.min(MAX_SAFE))
}

/// One `# key value` header into what it says; other headers (`# stash`) say nothing here.
fn header(entry: &[u8], into: &mut Branch) {
    let (key, value) = split_once(entry, b' ');
    match key {
        b"branch.oid" if value != b"(initial)" => into.head = Some(text(value)),
        b"branch.head" if value != b"(detached)" => into.branch = Some(text(value)),
        b"branch.upstream" => into.upstream = Some(text(value)),
        b"branch.ab" => {
            let (ahead, behind) = split_once(value, b' ');
            into.ahead = count(ahead);
            into.behind = count(split_once(behind, b' ').0);
        }
        _ => {}
    }
}

/// `bytes` before and after the first `at`; all of it and nothing when there is none.
fn split_once(bytes: &[u8], at: u8) -> (&[u8], &[u8]) {
    bytes
        .iter()
        .position(|&b| b == at)
        .map_or((bytes, &[]), |i| {
            (
                bytes.get(..i).unwrap_or(bytes),
                bytes.get(i + 1..).unwrap_or(&[]),
            )
        })
}

/// A tracked record's fields (`XY sub mH mI mW hH hI …`): its two states, and its path after
/// `skip` more space-separated fields; none when there is no path.
fn tracked(fields: &[u8], skip: usize) -> Option<GitFile> {
    let xy = split_once(fields, b' ').0;
    let mut rest = fields;
    for _ in 0..skip {
        rest = rest
            .iter()
            .position(|&b| b == b' ')
            .map(|i| rest.get(i + 1..))??;
    }
    (!rest.is_empty()).then(|| GitFile {
        path: text(rest),
        from: None,
        index: state(xy.first()),
        worktree: state(xy.get(1)),
    })
}

fn untracked(path: &[u8], kind: GitState) -> GitFile {
    GitFile {
        path: text(path),
        from: None,
        index: kind,
        worktree: kind,
    }
}

/// Reads `output` whole: the headers, and every changed file `keep` keeps, stopping once more
/// than `cap` are kept (git prints the headers first, so nothing is left unread that matters).
pub fn parse_status(output: &[u8], cap: usize, mut keep: impl FnMut(&GitFile) -> bool) -> Parsed {
    let mut parsed = Parsed {
        files: Vec::with_capacity(cap.min(256)),
        ..Parsed::default()
    };
    let mut entries = output.split(|&b| b == 0);
    while let Some(entry) = entries.next() {
        let rest = entry.get(2..).unwrap_or(&[]);
        let file = match entry.first() {
            Some(b'#') if entry.get(1) == Some(&b' ') => {
                header(rest, &mut parsed.branch);
                None
            }
            Some(b'1') => tracked(rest, 7),
            // `2 XY sub mH mI mW hH hI Xscore path`, then its old path as the next entry.
            Some(b'2') if entry.get(1) == Some(&b' ') => {
                let from = entries.next().map(text);
                tracked(rest, 8).map(|file| GitFile { from, ..file })
            }
            Some(b'2') => tracked(rest, 8),
            Some(b'u') => tracked(rest, 9).map(|file| GitFile {
                index: GitState::Conflicted,
                worktree: GitState::Conflicted,
                ..file
            }),
            Some(b'?') => Some(untracked(rest, GitState::Untracked)),
            Some(b'!') => Some(untracked(rest, GitState::Ignored)),
            _ => None,
        };
        if let Some(file) = file.filter(&mut keep) {
            if parsed.files.len() == cap {
                parsed.more = true;
                break;
            }
            parsed.files.push(file);
        }
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::result;
    use GitState::{Conflicted, Modified, Renamed, Unmodified, Untracked};
    use localixd_contracts::ext::git::GIT_FILES;

    fn file(path: &str, from: Option<&str>, index: GitState, worktree: GitState) -> GitFile {
        GitFile {
            path: path.to_owned(),
            from: from.map(str::to_owned),
            index,
            worktree,
        }
    }

    /// The branch headers and every kind of record, spaces in paths kept.
    #[test]
    fn headers_and_every_kind_of_record_spaces_in_paths_kept() {
        let output = [
            "# branch.oid 1234abcd",
            "# branch.head main",
            "# branch.upstream origin/main",
            "# branch.ab +2 -1",
            "1 .M N... 100644 100644 100644 aa bb a file.txt",
            "2 R. N... 100644 100644 100644 aa bb R100 new name.txt",
            "old name.txt",
            "u UU N... 100644 100644 100644 100644 aa bb cc both.txt",
            "? new.txt",
            "",
        ]
        .join("\0");
        let status = result(parse_status(output.as_bytes(), GIT_FILES, |_| true), false);
        assert_eq!(status.head.as_deref(), Some("1234abcd"));
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!((status.ahead.get(), status.behind.get()), (2, 1));
        assert!(status.repository && !status.truncated);
        assert_eq!(
            status.files,
            [
                file("a file.txt", None, Unmodified, Modified),
                file("new name.txt", Some("old name.txt"), Renamed, Unmodified),
                file("both.txt", None, Conflicted, Conflicted),
                file("new.txt", None, Untracked, Untracked),
            ]
        );
    }

    #[test]
    fn an_initial_or_detached_head_and_unreadable_counts_say_nothing() {
        let output = b"# branch.oid (initial)\0# branch.head (detached)\0# branch.ab x \0";
        let branch = parse_status(output, 1, |_| true).branch;
        assert_eq!(branch, Branch::default());
        let huge = b"# branch.ab +99999999999999999999999 -9007199254740993\0";
        let branch = parse_status(huge, 1, |_| true).branch;
        assert_eq!((branch.ahead, branch.behind), (MAX_SAFE, MAX_SAFE));
    }

    #[test]
    fn parsing_stops_once_more_than_the_cap_are_kept() {
        let output = "? a\0? b\0? c\0? d\0";
        let parsed = parse_status(output.as_bytes(), 2, |file| file.path != "a");
        let paths: Vec<&str> = parsed.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            (paths.as_slice(), parsed.more),
            (["b", "c"].as_slice(), true)
        );
        let exact = parse_status(output.as_bytes(), 4, |_| true);
        assert!(!exact.more && exact.files.len() == 4);
        assert!(result(exact, true).truncated, "an output cut is truncated");
    }
}
