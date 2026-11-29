//! The fuzz targets' properties on stable (V5): every seed in `fuzz/corpus/config_*` (so the
//! corpus a fuzzing run starts from stays meaningful as the files change), the recorded fixture's
//! texts, and random text near each file's grammar.

use std::path::Path;

use proptest::prelude::*;

use super::fuzzing::{
    TARGETS, access_toml, daemon_toml, harness_icon, harnesses_toml, installed_json,
};
use super::properties::seeded;

#[test]
fn every_seed_of_every_config_target_holds_its_property() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus");
    for (target, property) in TARGETS {
        let mut seeds = 0;
        for entry in std::fs::read_dir(corpus.join(target)).unwrap() {
            property(&std::fs::read(entry.unwrap().path()).unwrap());
            seeds += 1;
        }
        assert!(seeds >= 3, "{target}: {seeds} seeds");
    }
}

#[test]
fn every_text_of_the_recorded_fixture_holds_its_files_property() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/recorded.json");
    let cases: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let texts = |section: &str, key: &str| -> Vec<String> {
        cases[section]
            .as_array()
            .unwrap()
            .iter()
            .map(|case| case[key].as_str().unwrap().to_owned())
            .collect()
    };
    for text in texts("harnesses", "text") {
        harnesses_toml(text.as_bytes());
    }
    for text in texts("access", "text") {
        access_toml(text.as_bytes());
    }
    for text in texts("daemon", "text") {
        daemon_toml(text.as_bytes());
    }
    for icon in texts("icons", "icon") {
        harness_icon(icon.as_bytes());
    }
}

/// Text made of the pieces each grammar is made of, so random cases reach past the first error.
fn near(pieces: &'static [&'static str]) -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(prop::sample::select(pieces), 0..24)
        .prop_map(|parts| parts.concat().into_bytes())
}

const TOML: &[&str] = &[
    "[devices.phone]",
    "[devices.\"a\"]",
    "[listen]",
    "[link]",
    "[[harness]]",
    "[defaults]",
    "[profiles.p]",
    "\n",
    " ",
    "# c",
    "profile = \"chat\"",
    "name = \"N\"",
    "allow = [\"fs.browse\"]",
    "deny = []",
    "folders = [\"~/x\"]",
    "expires = \"2027-01-01\"",
    "devices = { a = { profile = \"chat\" } }",
    "devices.b.profile = \"viewer\"",
    "socket = false",
    "tcp = \"127.0.0.1:1\"",
    "url = \"wss://a.example/l\"",
    "url = \"ws://127.0.0.1/l\"",
    "id = \"x\"",
    "argv = [\"x\"]",
    "extends = \"codex\"",
    "disabled = true",
    "default = \"x\"",
    "ask_timeout_seconds = 60",
    "pairing_profile = \"chat\"",
    "\"\"\"",
    "'",
    "=",
    "{",
    "}",
    "[",
    "]",
    ",",
];

const JSON: &[&str] = &[
    "[",
    "]",
    "{",
    "}",
    ",",
    ":",
    "\"id\"",
    "\"x\"",
    "\"name\"",
    "\"argv\"",
    "[\"x\"]",
    "\"version\"",
    "2",
    "\"tokens\"",
    "\"keys\"",
    "{}",
    "null",
    "\"requires\"",
    "[{\"command\":\"x\"}]",
];

const SVG: &[&str] = &[
    "<svg",
    "<svg>",
    " ",
    "\t",
    "\u{feff}",
    "<?xml",
    "?>",
    "<script>",
    "onload=",
    "href=\"#a\"",
    "href=x",
    "url(#a)",
    "url( #a)",
    "javascript:",
    "<!DOCTYPE",
    "@import",
    ">",
    "/",
    "\"",
    "'",
];

proptest! {
    #![proptest_config(seeded(512))]

    #[test]
    fn random_toml_holds_every_toml_files_property(data in near(TOML)) {
        harnesses_toml(&data);
        access_toml(&data);
        daemon_toml(&data);
    }

    #[test]
    fn random_json_holds_every_json_files_property(data in near(JSON)) {
        for (_, property) in TARGETS {
            property(&data);
        }
        installed_json(&data);
    }

    #[test]
    fn random_svg_and_bytes_hold_the_icons_property(data in near(SVG), bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        harness_icon(&data);
        for (_, property) in TARGETS {
            property(&bytes);
        }
    }
}
