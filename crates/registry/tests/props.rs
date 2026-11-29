//! Properties of the registry's parsers and of detection (test-proptest-properties, V5 on
//! stable): the fuzz targets' properties over their seeds and over random text near each grammar,
//! entries written and read back, versions and specs against a model of their grammar, and
//! detection over random trees, whatever order the reads are answered in. Seeded, so a failure
//! repeats (`PROPTEST_RNG_SEED`).

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

#[path = "support/fuzzing.rs"]
mod fuzzing;
#[path = "support/tree.rs"]
#[allow(dead_code, reason = "each test file uses part of the support")]
mod tree;

use std::path::Path;

use localixd_registry::entry::{EntryVersion, is_version};
use localixd_registry::names::{PackageKind, pinned_package};
use localixd_registry::{
    DetectMachine, Detection, Platform, Read, Snapshot, detect, detect_with, parse_entry,
};
use proptest::prelude::*;
use serde_json::json;
use tree::{Node, Tree, link, text};

#[test]
fn every_seed_of_every_registry_target_holds_its_property() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus");
    for (target, property) in fuzzing::TARGETS {
        let mut seeds = 0;
        for entry in std::fs::read_dir(corpus.join(target)).unwrap() {
            property(&std::fs::read(entry.unwrap().path()).unwrap());
            seeds += 1;
        }
        assert!(seeds >= 3, "{target}: {seeds} seeds");
    }
}

fn near(pieces: &'static [&'static str]) -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(prop::sample::select(pieces), 0..24)
        .prop_map(|parts| parts.concat().into_bytes())
}

const JSON: &[&str] = &[
    "{",
    "}",
    "[",
    "]",
    ",",
    ":",
    "\"agents\"",
    "\"id\"",
    "\"x-y\"",
    "\"name\"",
    "\"N\"",
    "\"version\"",
    "\"1.2.3\"",
    "\"1.2.3-rc.1\"",
    "\"description\"",
    "\"d\"",
    "\"distribution\"",
    "\"npx\"",
    "\"uvx\"",
    "\"binary\"",
    "\"package\"",
    "\"@a/b@1.0.0\"",
    "\"args\"",
    "\"env\"",
    "\"A_B\"",
    "\"darwin-aarch64\"",
    "\"linux-x86_64-musl\"",
    "\"archive\"",
    "\"https://e.example/a.tgz\"",
    "\"cmd\"",
    "\"./bin/a\"",
    "\"../x\"",
    "\"sha256\"",
    "\"aAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaA\"",
    "null",
    "1",
    "true",
    "\"url\"",
    "\"fetchedAt\"",
    "\"entries\"",
    "\"icons\"",
    "\"from\"",
    "\"svg\"",
];

const SPECS: &[&str] = &[
    "@", "a", "-", "/", "==", "1", ".", "[", "]", "x", "^", "~", "latest", "0", "@s/",
];

const SHIMS: &[&str] = &[
    "#!/bin/sh\n",
    "$basedir",
    "${basedir}",
    "/",
    "node_modules",
    "/node_modules/",
    "x",
    "\"",
    " ",
    ":",
    "@a",
    "é",
    "\u{a0}",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn random_text_near_each_grammar_holds_its_targets_property(
        json in near(JSON), spec in near(SPECS), shim in near(SHIMS),
    ) {
        fuzzing::registry_entries(&json);
        fuzzing::registry_cache(&json);
        fuzzing::registry_names(&spec);
        fuzzing::registry_shim(&shim);
    }

    /// The version grammar against a model of it: `n.n.n` with an optional `-` and a tail of
    /// letters, digits, dots and dashes; anything else is refused, and nothing taken can name
    /// another folder.
    #[test]
    fn a_version_is_taken_exactly_when_the_grammar_says(
        numbers in prop::collection::vec("[0-9]{1,3}", 1..5),
        pre in prop::option::of("[0-9A-Za-z.\\-/_ ]{0,6}"),
    ) {
        let text = match &pre { Some(pre) => format!("{}-{pre}", numbers.join(".")), None => numbers.join(".") };
        let model = numbers.len() == 3
            && pre.as_ref().is_none_or(|pre| !pre.is_empty() && pre.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'));
        prop_assert_eq!(is_version(&text), model, "{}", text);
        if let Some(version) = EntryVersion::parse(&text) {
            prop_assert!(!version.as_str().contains('/') && version.as_str() != "..");
        }
    }

    /// A spec pinned once is pinned: it ends in a version, and pinning it again changes nothing.
    #[test]
    fn a_pinned_spec_names_one_version(spec in "(@[a-z]{1,4}/)?[a-z0-9~]{1,6}(@|==)?[0-9a-z.^]{0,6}") {
        for kind in [PackageKind::Npx, PackageKind::Uvx] {
            if let Ok(pinned) = pinned_package(&spec, "4.5.6", kind) {
                let version = pinned.rsplit(['@', '=']).next().unwrap();
                prop_assert!(is_version(version), "{} gave {}", spec, pinned);
                prop_assert_eq!(pinned_package(&pinned, "7.8.9", kind), Ok(pinned.clone()));
            }
        }
    }

    /// An entry written back reads as itself.
    #[test]
    fn an_entry_reads_back_as_itself(
        id in "[a-z][a-z0-9-]{0,8}",
        name in "[A-Za-z ]{1,12}",
        version in "[0-9]{1,2}\\.[0-9]{1,2}\\.[0-9]{1,2}(-[a-z0-9.]{1,4})?",
        package in prop::option::of("(@[a-z]{1,4}/)?[a-z]{1,6}"),
        args in prop::collection::vec("[ -~]{0,6}", 0..3),
        digest in prop::option::of("[0-9a-fA-F]{64}"),
        platforms in prop::sample::subsequence(Platform::ALL.to_vec(), 0..4),
        env in prop::collection::btree_map("[A-Z_][A-Z0-9_]{0,4}", "[ -~]{0,4}", 0..3),
    ) {
        let mut binary = serde_json::Map::new();
        for platform in &platforms {
            let mut target = json!({ "archive": "https://e.example/a.tgz", "cmd": "./a", "args": args, "env": env });
            if let Some(digest) = &digest { target["sha256"] = json!(digest); }
            binary.insert(platform.as_str().to_owned(), target);
        }
        let mut distribution = json!({ "binary": binary });
        if let Some(package) = &package { distribution["npx"] = json!({ "package": package, "args": args }); }
        let raw = json!({ "id": id, "name": name, "version": version, "description": "d", "distribution": distribution });
        let entry = parse_entry(&raw).unwrap();
        prop_assert_eq!(parse_entry(&serde_json::to_value(&entry).unwrap()), Ok(entry));
    }

    /// Over a random tree: whatever is found is a command on PATH and requires itself, and the
    /// answer does not depend on the order in which a round's reads are answered, nor on how many
    /// of them a round answers.
    #[test]
    fn detection_finds_only_commands_on_path_in_any_order(
        names in prop::collection::vec(prop::sample::select(vec!["example-agent", "agent", "abc", "opencode"]), 1..6),
        links in prop::collection::vec(any::<bool>(), 6),
        reverse in any::<bool>(),
    ) {
        let mut spec: Vec<(String, Node)> = Vec::new();
        for (at, name) in names.iter().enumerate() {
            let folder = if at % 2 == 0 { "/opt/bin" } else { "/home/me/.agent/bin" };
            if links[at] {
                spec.push((format!("{folder}/{name}"), link(format!("/opt/cellar/{name}-cli/{name}"))));
                spec.push((format!("/opt/cellar/{name}-cli/{name}"), text("build")));
            } else {
                spec.push((format!("{folder}/{name}"), text("build")));
            }
        }
        let entries: Vec<_> = ["example-agent", "agent", "abc", "opencode"]
            .iter()
            .map(|cmd| parse_entry(&json!({
                "id": format!("x-{cmd}"), "name": "N", "version": "1.0.0", "description": "d",
                "distribution": { "binary": { "darwin-aarch64": { "archive": "https://e.example/a.tgz", "cmd": format!("./{cmd}") } } },
            })).unwrap())
            .collect();
        let machine = DetectMachine {
            path: Some("/opt/bin:/home/me/.agent/bin:relative".to_owned()),
            platform: Some(Platform::DarwinAarch64),
            excluded: vec!["/home/me/.localixd".to_owned()],
        };
        let mut forward = Tree::new(spec.clone(), &[]);
        let found = detect_with(&entries, &machine, |read| forward.answer(read));
        // The same tree, each round's reads answered backwards, or only the first of them.
        let mut other = Tree::new(spec, &[]);
        let mut snapshot = Snapshot::new();
        let again = loop {
            match detect(&entries, &machine, &snapshot) {
                Detection::Found(found) => break found,
                Detection::Needs(reads) => {
                    let mut reads: Vec<Read> = reads.into_iter().collect();
                    if reverse { reads.reverse(); } else { reads.truncate(1); }
                    for read in reads {
                        let answered = other.answer(&read);
                        snapshot.answer(&read, answered);
                    }
                }
            }
        };
        prop_assert_eq!(&found, &again);
        for harness in &found {
            let command = harness.definition.argv.args()[0].as_str();
            prop_assert!(command.starts_with("/opt/bin/") || command.starts_with("/home/me/.agent/bin/"));
            let required = harness.definition.requires.as_ref().unwrap()[0].command.as_str();
            prop_assert_eq!(required, command);
        }
    }
}
