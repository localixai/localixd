//! Detection over a made-up tree: packages, builds and the folders they are found in.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

#[path = "detect/builds.rs"]
mod builds;
#[path = "support/entries.rs"]
#[allow(dead_code, reason = "each test file uses part of the support")]
mod entries;
#[path = "detect/packages.rs"]
mod packages;
#[path = "support/tree.rs"]
#[allow(dead_code, reason = "each test file uses part of the support")]
mod tree;

use localixd_registry::{DetectMachine, Detected, Entry, How, Platform, detect_with};
use tree::{Node, Tree};

pub(crate) const PKG: &str = "/node_modules/@example/agent";

pub(crate) fn machine(path: &str, excluded: &[&str]) -> DetectMachine {
    DetectMachine {
        path: Some(path.to_owned()),
        platform: Some(Platform::DarwinAarch64),
        excluded: excluded.iter().map(|folder| (*folder).to_owned()).collect(),
    }
}

pub(crate) fn run(entries: &[Entry], tree: &mut Tree, path: &str) -> Vec<Detected> {
    detect_with(entries, &machine(path, &["/home/me/.lr"]), |read| {
        tree.answer(read)
    })
}

pub(crate) fn found(
    entries: &[Entry],
    spec: Vec<(String, Node)>,
    path: &str,
) -> Vec<(Vec<String>, How)> {
    let mut tree = Tree::new(spec, &[]);
    run(entries, &mut tree, path)
        .into_iter()
        .map(|harness| {
            let argv = harness
                .definition
                .argv
                .args()
                .iter()
                .map(|arg| arg.as_str().to_owned())
                .collect();
            (argv, harness.how)
        })
        .collect()
}

pub(crate) fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}
