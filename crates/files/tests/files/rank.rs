//! Search ranking: a whole name first, then a start, then inside a name, then the path, then
//! scattered; an empty query answers the shortest paths, folders among them. Searches of a real
//! root are `crates/fs/tests/fs/search.rs`.

use localixd_contracts::ext::files::{MatchKind, SearchMatch};
use localixd_files::rank::rank;
use proptest::prelude::*;

fn paths(matches: &[SearchMatch]) -> Vec<&str> {
    matches.iter().map(|found| found.path.as_str()).collect()
}

const ALL: &[&str] = &[
    "src/app/main.rs",
    "src/main.rs",
    "docs/domain.md",
    "main/readme.md",
    "m/a/i/n.txt",
];

#[test]
fn a_whole_name_first_then_a_start_then_inside_a_name_then_the_path_then_scattered() {
    assert_eq!(
        paths(&rank(ALL, "main.rs", 10)),
        ["src/main.rs", "src/app/main.rs"]
    );
    assert_eq!(
        paths(&rank(ALL, "main", 3)),
        ["main", "src/main.rs", "src/app/main.rs"]
    );
    assert!(paths(&rank(ALL, "MAIN", 10)).contains(&"docs/domain.md"));
    assert_eq!(paths(&rank(ALL, "app/m", 10)), ["src/app/main.rs"]);
    assert_eq!(rank(ALL, "zzz", 10), Vec::new());
}

#[test]
fn an_empty_query_answers_the_shortest_paths_folders_among_them() {
    let dir = |path: &str| SearchMatch {
        path: path.to_owned(),
        kind: MatchKind::Dir,
    };
    assert_eq!(rank(&["a/b/c.txt", "z.txt"], "", 2), [dir("a"), dir("a/b")]);
}

#[test]
fn lengths_and_order_are_javascripts_for_names_past_ascii() {
    // "é" is one UTF-16 unit and two UTF-8 bytes: "rs" is at 2 in "é.rs" as JavaScript counts
    // (by bytes, 3, and "ab.rs" would tie it and win as the shorter).
    assert_eq!(paths(&rank(&["ab.rs", "é.rs"], "rs", 2)), ["é.rs", "ab.rs"]);
    // Equal scores and UTF-16 lengths: U+1F600 (a surrogate pair, 0xD83D first) sorts before
    // U+FF5E in JavaScript, after it by code point.
    let found = rank(&["x\u{ff5e}\u{ff5e}", "x\u{1f600}"], "x", 2);
    assert_eq!(paths(&found), ["x\u{1f600}", "x\u{ff5e}\u{ff5e}"]);
    // A query trimmed as JavaScript trims: the byte order mark too.
    assert_eq!(
        paths(&rank(&["main.rs"], "\u{feff} main.rs ", 1)),
        ["main.rs"]
    );
}

fn path() -> impl Strategy<Value = String> {
    let segment = prop::sample::select(vec!["a", "b", "src", "main", "lib", "Ma", "é", "x.rs"]);
    // A file's name ends in `.f`, which no folder's does: a file and a folder never share a path,
    // as on a real file system.
    prop::collection::vec(segment, 1..5).prop_map(|parts| format!("{}.f", parts.join("/")))
}

proptest! {
    #![proptest_config(super::config(256))]

    /// Only the best `limit` are sorted: the answer is the full order cut at `limit`.
    #[test]
    fn the_best_few_are_the_full_order_cut(
        files in prop::collection::vec(path(), 0..40),
        query in prop::sample::select(vec!["", "a", "main", "src/m", "ma", "é", "xrs", "zz", "f"]),
        limit in 0_usize..12,
    ) {
        let mut files = files;
        files.sort();
        files.dedup();
        let all = rank(&files, query, usize::MAX);
        let few = rank(&files, query, limit);
        prop_assert_eq!(&few[..], &all[..limit.min(all.len())]);
    }
}
