//! A root searched on the machine, its listing read as the shell reads it: git's own output in a
//! repository (run here by hand, as `localixd-process` will run it), else a walk of the tree.
//! In a repository, what git lists, ignored files and nested repositories left out; elsewhere, a
//! walk that skips `.git` and `node_modules` and never follows a link. Keystrokes close together
//! share one listing and a later search reads again; in 5 000 files of a repository one is found
//! by its name, and a page is filled by the next keystroke.

use std::path::Path;
use std::process::Command;

use localixd_contracts::time::Now;
use localixd_files::listing::{GIT_ARGS, LISTING_BYTES, Listing, Walk, from_git};
use localixd_files::listings::{Ask, FRESH_MS, Listings};
use localixd_files::rank::rank;
use localixd_fs::tree::walk_entries;

use super::Folder;

fn git(root: &Path, args: &[&str]) {
    let done = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}");
}

/// The listing as the shell reads it: git's, else a walk.
fn listing(root: &Path) -> Listing {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(GIT_ARGS)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    if out.status.success() {
        return from_git(&out.stdout, out.stdout.len() > LISTING_BYTES);
    }
    let mut walk = Walk::new();
    while let Some(folder) = walk.next_folder() {
        let entries = walk_entries(&root.join(folder));
        walk.entries(entries.iter().map(|(name, dir)| (name.as_str(), *dir)));
    }
    walk.finish()
}

fn search(root: &Path, query: &str, limit: usize) -> (Vec<String>, bool) {
    let listed = listing(root);
    let found = rank(&listed.files, query, limit);
    (
        found.into_iter().map(|m| m.path).collect(),
        listed.truncated,
    )
}

#[test]
fn in_a_repository_what_git_lists_ignored_files_and_nested_repositories_left_out() {
    let root = Folder::new();
    git(&root.path, &["init", "-q"]);
    for file in [
        "src/index.rs",
        "build/out.js",
        "node_modules/pkg/index.js",
        "notes.txt",
    ] {
        root.write(file, "");
    }
    root.write(".gitignore", "build/\nnode_modules/\n");
    std::fs::create_dir_all(root.at("vendor/other")).unwrap();
    git(&root.at("vendor/other"), &["init", "-q"]);
    assert_eq!(
        search(&root.path, "index", 10),
        (vec!["src/index.rs".to_owned()], false)
    );
    assert_eq!(search(&root.path, "out", 10).0, Vec::<String>::new());
}

#[test]
fn elsewhere_a_walk_that_skips_git_and_node_modules_and_never_follows_a_link() {
    let (root, outside) = (Folder::new(), Folder::new());
    for file in [
        "a/deep/target.rs",
        "node_modules/target.js",
        ".git/target",
        "b.txt",
    ] {
        root.write(file, "");
    }
    outside.write("target.secret", "");
    root.link("out", &outside.path);
    assert_eq!(search(&root.path, "target", 10).0, ["a/deep/target.rs"]);
}

#[test]
fn keystrokes_close_together_share_one_listing_a_later_search_reads_again() {
    let root = Folder::new();
    root.write("one.txt", "");
    let mut listings: Listings<()> = Listings::new();
    let mut ask = |at: u64| match listings.ask(Now::from_millis(at), "root") {
        Ask::Ready(listed) => (*listed).clone(),
        Ask::Start(ticket) => (*listings.listed(ticket, listing(&root.path)).0).clone(),
        Ask::Pending(_) => panic!("nothing reads in between"),
    };
    let first = ask(0);
    assert_eq!(rank(&first.files, "one", 5)[0].path, "one.txt");
    root.write("two.txt", "");
    assert_eq!(rank(&ask(1).files, "two", 5), Vec::new());
    assert_eq!(rank(&ask(FRESH_MS).files, "two", 5)[0].path, "two.txt");
}

#[test]
fn five_thousand_files_of_a_repository_one_found_by_name_a_page_filled_by_the_next_keystroke() {
    let root = Folder::new();
    git(&root.path, &["init", "-q"]);
    for i in 0..5_000 {
        root.write(&format!("pkg{}/mod{}/file{i}.rs", i % 50, i % 997), "");
    }
    git(&root.path, &["add", "."]);
    let listed = listing(&root.path);
    assert_eq!(
        rank(&listed.files, "file4242", 20)[0].path,
        "pkg42/mod254/file4242.rs"
    );
    assert_eq!(rank(&listed.files, "mod99/file", 20).len(), 20);
}
