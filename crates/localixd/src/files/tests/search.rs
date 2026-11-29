//! A root searched through the shell: git run by `localixd-process`, the walk, the listings task.
//! In a repository, what git lists, with ignored files and nested repositories left out;
//! elsewhere, a walk that skips `.git` and `node_modules` and never follows a link; keystrokes
//! close together share one listing, and a change the daemon made reads it again (the read again
//! after `FRESH_MS` is `crates/files/tests/files/listings.rs`, on a clock the test moves).

use std::path::Path;
use std::process::Command;

use localixd_contracts::wire::Whole;
use localixd_core::{FilesDone, FilesOp};

use super::{Files, Folder, path};

fn git(root: &Path, args: &[&str]) {
    let done = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}");
}

async fn search(files: &Files, root: &Folder, query: &str) -> (Vec<String>, bool) {
    let op = FilesOp::Search {
        query: path(query),
        limit: Whole::new(10).unwrap(),
    };
    match files.call(root, op).await.unwrap() {
        FilesDone::Found(found) => (
            found.matches.into_iter().map(|m| m.path).collect(),
            found.truncated,
        ),
        other @ (FilesDone::Listed(_)
        | FilesDone::Read(_)
        | FilesDone::Written(_)
        | FilesDone::Changed) => panic!("not a search: {other:?}"),
    }
}

#[tokio::test]
async fn in_a_repository_what_git_lists_ignored_files_and_nested_repositories_left_out() {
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
    let files = Files::start();
    let found = search(&files, &root, "index").await;
    assert_eq!(found, (vec!["src/index.rs".to_owned()], false));
    assert_eq!(search(&files, &root, "out").await.0, Vec::<String>::new());
}

#[tokio::test]
async fn elsewhere_a_walk_that_skips_git_and_node_modules_and_never_follows_a_link() {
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
    let files = Files::start();
    assert_eq!(
        search(&files, &root, "target").await.0,
        ["a/deep/target.rs"]
    );
}

#[tokio::test]
async fn keystrokes_close_together_share_one_listing_a_change_made_here_reads_again() {
    let root = Folder::new();
    root.write("one.txt", "");
    let files = Files::start();
    assert_eq!(search(&files, &root, "one").await.0, ["one.txt"]);
    // Made by someone else: the listing of the keystrokes before is kept.
    root.write("two.txt", "");
    assert_eq!(search(&files, &root, "two").await.0, Vec::<String>::new());
    // A change the daemon made: read again on the next search.
    let made = files
        .call(&root, FilesOp::Mkdir { path: path("dir") })
        .await;
    assert!(made.is_ok());
    assert_eq!(search(&files, &root, "two").await.0, ["two.txt"]);
}
