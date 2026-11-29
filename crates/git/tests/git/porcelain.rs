//! V1 for the parsers: a model of what git reports (branch headers and every kind of record),
//! written as `status --porcelain=v2 -z` writes it, reads back as the model says; any bytes at
//! all never panic; the cap and the filter take exactly the model's prefix. The same for the
//! branch and log formats the operations ask for.

use localixd_contracts::ext::git::{GitBranch, GitCommit, GitFile, GitState};
use localixd_contracts::wire::Count;
use localixd_git::{Branch, parse_branches, parse_log, parse_status};
use std::fmt::Write as _;

use proptest::prelude::*;

/// One record git writes, with the path it names.
#[derive(Debug, Clone)]
enum Record {
    /// `1 XY …`: changed in place.
    Changed { xy: [u8; 2], path: String },
    /// `2 XY … Xscore path\0from`: renamed or copied.
    Moved {
        xy: [u8; 2],
        path: String,
        from: String,
    },
    /// `u XY …`: in a conflict.
    Conflict { path: String },
    /// `? path`, `! path`.
    Untracked { path: String, ignored: bool },
}

#[derive(Debug, Clone)]
struct Model {
    head: Option<String>,
    branch: Option<String>,
    upstream: Option<String>,
    ab: Option<(u64, u64)>,
    records: Vec<Record>,
}

fn letter() -> impl Strategy<Value = u8> {
    prop::sample::select(b".MTADRCU".to_vec())
}

fn state(letter: u8) -> GitState {
    match letter {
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

/// A path as `-z` writes it: anything but NUL, spaces, newlines, `#` and non-ASCII included.
fn path() -> impl Strategy<Value = String> {
    "[^\0]{1,24}"
}

fn word() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9/._-]{1,20}"
}

fn record() -> impl Strategy<Value = Record> {
    let xy = || (letter(), letter()).prop_map(|(x, y)| [x, y]);
    prop_oneof![
        (xy(), path()).prop_map(|(xy, path)| Record::Changed { xy, path }),
        (xy(), path(), path()).prop_map(|(xy, path, from)| Record::Moved { xy, path, from }),
        path().prop_map(|path| Record::Conflict { path }),
        (path(), any::<bool>()).prop_map(|(path, ignored)| Record::Untracked { path, ignored }),
    ]
}

fn model() -> impl Strategy<Value = Model> {
    (
        prop::option::of(word()),
        prop::option::of(word()),
        prop::option::of(word()),
        prop::option::of((0..10_000_u64, 0..10_000_u64)),
        prop::collection::vec(record(), 0..40),
    )
        .prop_map(|(head, branch, upstream, ab, records)| Model {
            head,
            branch,
            upstream,
            ab,
            records,
        })
}

/// The model as git writes it.
fn written(model: &Model) -> Vec<u8> {
    let mut entries: Vec<String> = Vec::new();
    entries.push(format!(
        "# branch.oid {}",
        model.head.as_deref().unwrap_or("(initial)")
    ));
    entries.push(format!(
        "# branch.head {}",
        model.branch.as_deref().unwrap_or("(detached)")
    ));
    if let Some(upstream) = &model.upstream {
        entries.push(format!("# branch.upstream {upstream}"));
    }
    if let Some((ahead, behind)) = model.ab {
        entries.push(format!("# branch.ab +{ahead} -{behind}"));
    }
    entries.push("# stash 3".to_owned());
    for record in &model.records {
        let xy = |xy: &[u8; 2]| String::from_utf8(xy.to_vec()).unwrap();
        match record {
            Record::Changed { xy: letters, path } => {
                entries.push(format!(
                    "1 {} N... 100644 100644 100644 aa bb {path}",
                    xy(letters)
                ));
            }
            Record::Moved {
                xy: letters,
                path,
                from,
            } => {
                entries.push(format!(
                    "2 {} N... 100644 100644 100644 aa bb R87 {path}",
                    xy(letters)
                ));
                entries.push(from.clone());
            }
            Record::Conflict { path } => {
                entries.push(format!(
                    "u UU N... 100644 100644 100644 100644 aa bb cc {path}"
                ));
            }
            Record::Untracked { path, ignored } => {
                entries.push(format!("{} {path}", if *ignored { '!' } else { '?' }));
            }
        }
    }
    let mut out = entries.join("\0").into_bytes();
    out.push(0);
    out
}

/// What the model says the files are.
fn files(model: &Model) -> Vec<GitFile> {
    let file = |path: &str, from: Option<&str>, index, worktree| GitFile {
        path: path.to_owned(),
        from: from.map(str::to_owned),
        index,
        worktree,
    };
    model
        .records
        .iter()
        .map(|record| match record {
            Record::Changed { xy, path } => file(path, None, state(xy[0]), state(xy[1])),
            Record::Moved { xy, path, from } => file(path, Some(from), state(xy[0]), state(xy[1])),
            Record::Conflict { path } => {
                file(path, None, GitState::Conflicted, GitState::Conflicted)
            }
            Record::Untracked {
                path,
                ignored: false,
            } => file(path, None, GitState::Untracked, GitState::Untracked),
            Record::Untracked {
                path,
                ignored: true,
            } => file(path, None, GitState::Ignored, GitState::Ignored),
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn what_git_writes_reads_back_as_the_model(model in model()) {
        let parsed = parse_status(&written(&model), usize::MAX, |_| true);
        let (ahead, behind) = model.ab.unwrap_or((0, 0));
        let branch = Branch { branch: model.branch.clone(), head: model.head.clone(), upstream: model.upstream.clone(), ahead, behind };
        prop_assert_eq!(parsed.branch, branch);
        prop_assert_eq!(parsed.files, files(&model));
        prop_assert!(!parsed.more);
    }

    #[test]
    fn the_cap_and_the_filter_keep_exactly_the_models_prefix(model in model(), cap in 0..50_usize, seed in any::<u64>()) {
        // A filter that keeps a file by its path alone, as hiding does.
        let keep = |file: &GitFile| !(file.path.len() as u64 ^ seed).is_multiple_of(3);
        let parsed = parse_status(&written(&model), cap, keep);
        let kept: Vec<GitFile> = files(&model).into_iter().filter(keep).collect();
        prop_assert_eq!(parsed.more, kept.len() > cap);
        prop_assert_eq!(parsed.files, kept.into_iter().take(cap).collect::<Vec<_>>());
    }

    #[test]
    fn any_bytes_at_all_are_read_without_a_panic(bytes in prop::collection::vec(any::<u8>(), 0..512), cap in 0..8_usize) {
        let parsed = parse_status(&bytes, cap, |_| true);
        prop_assert!(parsed.files.len() <= cap);
    }

    #[test]
    fn branches_read_back_as_written(branches in prop::collection::vec((word(), "[0-9a-f]{40}", prop::option::of(word()), 0..4_u8, 0..500_u64, 0..500_u64), 0..20)) {
        let mut out = String::new();
        let mut want = Vec::new();
        for (name, head, upstream, track, ahead, behind) in branches {
            let (words, a, b, gone) = match track {
                0 => (String::new(), 0, 0, false),
                1 => ("gone".to_owned(), 0, 0, true),
                2 => (format!("ahead {ahead}"), ahead, 0, false),
                _ => (format!("ahead {ahead}, behind {behind}"), ahead, behind, false),
            };
            writeln!(out, "{name}\0{head}\0{}\0{words}", upstream.clone().unwrap_or_default()).unwrap();
            want.push(GitBranch { name, head, upstream, ahead: Count::new(a).unwrap(), behind: Count::new(b).unwrap(), gone });
        }
        prop_assert_eq!(parse_branches(&out), want);
    }

    #[test]
    fn a_log_reads_back_as_written(commits in prop::collection::vec(("[0-9a-f]{40}", "[^\0\n\u{1e}]{0,30}", "[^\0\n\u{1e}]{1,20}", "2026-11-28T[0-9:]{8}\\+00:00"), 0..20)) {
        let mut out = String::new();
        let mut want = Vec::new();
        for (hash, subject, author, date) in commits {
            writeln!(out, "{hash}\0{subject}\0{author}\0{date}\u{1e}").unwrap();
            want.push(GitCommit { hash, subject, author, date });
        }
        prop_assert_eq!(parse_log(&out), want);
    }
}
