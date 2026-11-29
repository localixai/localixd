//! The listings searches share, and a root's listing from git or a walk: keystrokes close
//! together share one listing and a later search reads again (here with the clock the test
//! moves; the same case on a real root is `crates/fs/tests/fs/search.rs`).

use std::sync::Arc;

use localixd_contracts::ext::files::SEARCH_FILES;
use localixd_contracts::time::Now;
use localixd_files::listing::{Listing, Walk, from_git};
use localixd_files::listings::{Ask, FRESH_MS, KEPT_ROOTS, Listings};

fn at(millis: u64) -> Now {
    Now::from_millis(millis)
}

fn listing(files: &[&str]) -> Listing {
    Listing {
        files: files.iter().map(|&file| file.to_owned()).collect(),
        truncated: false,
    }
}

#[test]
fn keystrokes_close_together_share_one_listing_a_later_search_reads_again() {
    let mut listings: Listings<&str> = Listings::new();
    let Ask::Start(first) = listings.ask(at(0), "/r") else {
        panic!("the first search reads");
    };
    // A keystroke while it is read joins that read.
    let Ask::Pending(joined) = listings.ask(at(5), "/r") else {
        panic!("a search while it is read waits on it");
    };
    assert_eq!(joined, first);
    listings.wait(joined, "second").unwrap();
    let (one, waiting) = listings.listed(first, listing(&["one.txt"]));
    assert_eq!(waiting, ["second"]);
    let Ask::Ready(kept) = listings.ask(at(FRESH_MS - 1), "/r") else {
        panic!("a search within the fresh time shares the listing");
    };
    assert!(Arc::ptr_eq(&kept, &one));
    assert!(matches!(listings.ask(at(FRESH_MS), "/r"), Ask::Start(_)));
}

#[test]
fn a_change_made_here_forgets_every_listing_and_reads_in_flight_still_answer() {
    let mut listings: Listings<u8> = Listings::new();
    let Ask::Start(reading) = listings.ask(at(0), "/r") else {
        panic!("reads");
    };
    listings.wait(reading, 1).unwrap();
    listings.forget();
    assert!(listings.is_empty());
    let Ask::Start(again) = listings.ask(at(1), "/r") else {
        panic!("forgotten: read again");
    };
    assert_ne!(again, reading);
    assert_eq!(listings.listed(reading, listing(&[])).1, [1]);
    // The old read's answer is not kept for the root: the new read's is.
    assert!(matches!(listings.ask(at(2), "/r"), Ask::Pending(t) if t == again));
    assert_eq!(listings.wait(reading, 2), Err(2));
}

#[test]
fn at_most_eight_roots_are_kept_the_one_read_longest_ago_going_first() {
    let mut listings: Listings<()> = Listings::new();
    for n in 0..=KEPT_ROOTS {
        let Ask::Start(ticket) = listings.ask(at(0), &format!("/r{n}")) else {
            panic!("each new root reads");
        };
        listings.listed(ticket, listing(&[]));
    }
    assert_eq!(listings.len(), KEPT_ROOTS);
    assert!(matches!(listings.ask(at(1), "/r0"), Ask::Start(_)));
    assert!(matches!(listings.ask(at(1), "/r2"), Ask::Ready(_)));
}

#[test]
fn a_failed_read_keeps_nothing_and_answers_its_waiters() {
    let mut listings: Listings<u8> = Listings::new();
    let Ask::Start(ticket) = listings.ask(at(0), "/r") else {
        panic!("reads");
    };
    listings.wait(ticket, 7).unwrap();
    assert_eq!(listings.failed(ticket), [7]);
    assert!(matches!(listings.ask(at(1), "/r"), Ask::Start(_)));
}

#[test]
fn gits_listing_drops_nested_repositories_a_cut_tail_and_stops_at_the_most() {
    let out = b"src/index.rs\0vendor/other/\0notes.txt\0\0caf\xc3\xa9\0half";
    assert_eq!(
        from_git(out, true),
        Listing {
            files: vec!["src/index.rs".into(), "notes.txt".into(), "café".into()],
            truncated: true,
        }
    );
    assert_eq!(from_git(b"a\0b\0", false), listing(&["a", "b"]));
    let many: Vec<u8> = (0..=SEARCH_FILES)
        .flat_map(|n| format!("f{n}\0").into_bytes())
        .collect();
    let read = from_git(&many, false);
    assert_eq!(read.files.len(), SEARCH_FILES);
    assert!(read.truncated);
}

#[test]
fn a_walk_goes_breadth_first_skipping_git_and_packages_never_into_a_link() {
    let mut walk = Walk::new();
    assert_eq!(walk.next_folder(), Some(""));
    walk.entries([
        ("b.txt", false),
        ("a", true),
        (".git", true),
        ("out", false),
    ]);
    walk.entries([("node_modules", true), ("deep", true), ("x.rs", false)]);
    assert_eq!(walk.next_folder(), Some("a/deep"));
    walk.entries([("target.rs", false)]);
    assert_eq!(walk.next_folder(), None);
    assert_eq!(
        walk.finish(),
        listing(&["b.txt", "out", "a/x.rs", "a/deep/target.rs"])
    );
}

#[test]
fn a_walk_stops_at_the_most_files_and_says_it_was_cut() {
    let mut walk = Walk::new();
    let names: Vec<String> = (0..SEARCH_FILES).map(|n| format!("f{n}")).collect();
    walk.entries(names.iter().map(|name| (name.as_str(), false)));
    assert_eq!(walk.next_folder(), None);
    let listed = walk.finish();
    assert_eq!(listed.files.len(), SEARCH_FILES);
    assert!(listed.truncated);
}
