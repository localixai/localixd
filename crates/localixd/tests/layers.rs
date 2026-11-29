//! The layering rules (AGENTS.md R1-R5, P1, D1), checked on every crate's manifest and sources:
//! dependencies point inward only, the pure layers do no I/O and take no vendor crate beyond
//! their allow-list, no crate names a harness, and no dependency is renamed past these checks;
//! and C2, no source file over 300 lines of working code.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    reason = "test code: a broken fixture is the test's failure (clippy.toml allows this in #[test] fns only)"
)]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Each crate's directory under `crates/`, and the crates of ours its `[dependencies]` may name.
/// `None`: the composition root, which may name any but the test crates.
const LAYERS: &[(&str, Option<&[&str]>)] = &[
    // 0: contracts
    ("contracts", Some(&[])),
    // 1: pure
    ("core", Some(&["contracts"])),
    ("link", Some(&["contracts"])),
    ("e2e", Some(&[])),
    ("files", Some(&["contracts"])),
    ("git", Some(&["contracts"])),
    // A registry entry becomes a harness definition, held to its checks (R2).
    ("registry", Some(&["contracts", "harness"])),
    ("harness", Some(&["contracts"])),
    ("config", Some(&["contracts", "harness"])),
    // ACP v1 spoken to a v1 client or harness over the core's v2 frames (D3).
    ("acp1", Some(&["contracts"])),
    // 2: adapters
    ("acp", Some(&["contracts"])),
    ("transport", Some(&["contracts"])),
    ("store", Some(&["contracts"])),
    ("fs", Some(&["contracts"])),
    ("process", Some(&["contracts"])),
    ("http", Some(&["contracts"])),
    // 3: the app
    ("localixd", None),
    // tests
    ("testkit", Some(&["contracts", "core"])),
    // The live check speaks the contract's typed values, never a hand-written shape.
    ("conformance", Some(&["contracts"])),
];

/// Layers 0 and 1: sans-IO (P1).
const PURE: &[&str] = &[
    "contracts",
    "core",
    "link",
    "e2e",
    "files",
    "git",
    "registry",
    "harness",
    "config",
    "acp1",
];

/// The vendor crates a pure crate may take: computation only, no runtime, no I/O. A new one is a
/// design change, recorded in AGENTS.md (R2) first.
const PURE_VENDORS: &[&str] = &[
    "agent-client-protocol-schema",
    "serde",
    "serde_json",
    "thiserror",
    "snow",
    "toml",
    // e2e's cryptography and compression, computation only (AGENTS.md R2, 2026-11-28).
    "aes",
    "aes-gcm",
    "curve25519-dalek",
    "hkdf",
    "miniz_oxide",
    "pbkdf2",
    "sha2",
    "zeroize",
    // config's edits that keep the person's comments and layout (AGENTS.md R2, 2026-11-28).
    "toml_edit",
];

/// What a pure crate's sources never say (P1): a runtime, the file system, the network, a
/// process, a thread, the environment, a clock.
const IMPURE: &[&str] = &[
    "tokio",
    "std::fs",
    "std::net",
    "std::process",
    "std::thread",
    "std::env",
    "Instant::now",
    "SystemTime::now",
    "std::io::stdin",
    "std::io::stdout",
];

/// What no crate's working code says, in any case (D1): the daemon has no harness of its own,
/// and every one is a person's data. The words of the agents a person is likeliest to add, and of
/// their makers, so a preset, a vendor reader or a branch on one cannot come back unseen.
const HARNESS_WORDS: &[&str] = &["claude", "codex", "anthropic", "openai"];

/// Crates only tests use: nothing depends on them but as a dev-dependency.
const TEST_ONLY: &[&str] = &["testkit", "conformance"];

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn manifest(dir: &str) -> toml::Table {
    let path = crates_dir().join(dir).join("Cargo.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    text.parse().unwrap()
}

/// A manifest's `[dependencies]`: name → its table (or version string).
fn dependencies(dir: &str) -> BTreeMap<String, toml::Value> {
    manifest(dir)
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .map_or_else(BTreeMap::new, |table| {
            table
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect()
        })
}

fn ours(name: &str) -> Option<&str> {
    if name == "localixd" {
        Some("localixd")
    } else {
        name.strip_prefix("localixd-")
    }
}

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// A file of `src/` that only tests compile: `tests.rs`, `*_tests.rs`, `props.rs`, or one under
/// a `tests/` folder (each declared under `#[cfg(test)]` by its parent).
fn test_file(src: &Path, path: &Path) -> bool {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    let under_tests = path
        .strip_prefix(src)
        .is_ok_and(|inner| inner.components().any(|part| part.as_os_str() == "tests"));
    stem == "tests" || stem == "props" || stem.ends_with("_tests") || under_tests
}

/// Working code: a crate's `src/`, without its `#[cfg(test)]` modules' tail.
fn working_code(dir: &str) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    sources(&crates_dir().join(dir).join("src"), &mut files);
    files
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text
                .split("#[cfg(test)]")
                .next()
                .unwrap_or_default()
                .to_owned();
            (path, code)
        })
        .collect()
}

#[test]
fn every_crate_has_a_layer() {
    let mut dirs: Vec<String> = std::fs::read_dir(crates_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    dirs.sort();
    let mut known: Vec<String> = LAYERS.iter().map(|(dir, _)| (*dir).to_owned()).collect();
    known.sort();
    assert_eq!(
        dirs, known,
        "a crate without a row in LAYERS, or a row without a crate"
    );
}

#[test]
fn r1_r5_dependencies_point_inward() {
    for (dir, allowed) in LAYERS {
        for (name, _) in dependencies(dir) {
            let Some(ours) = ours(&name) else { continue };
            assert!(
                !TEST_ONLY.contains(&ours),
                "{dir} depends on the test crate {ours}"
            );
            assert_ne!(ours, "localixd", "{dir} depends on the app");
            if let Some(allowed) = allowed {
                assert!(
                    allowed.contains(&ours),
                    "{dir} may not depend on {ours} (allowed {allowed:?})"
                );
            }
        }
    }
}

#[test]
fn r2_pure_crates_take_only_pure_vendors() {
    for dir in PURE {
        for (name, _) in dependencies(dir) {
            if ours(&name).is_some() {
                continue;
            }
            assert!(
                PURE_VENDORS.contains(&name.as_str()),
                "{dir} takes {name}, not a pure vendor"
            );
        }
    }
}

#[test]
fn p1_pure_crates_do_no_io() {
    for dir in PURE {
        for (path, code) in working_code(dir) {
            for word in IMPURE {
                assert!(
                    !code.contains(word),
                    "{}: says {word} (P1: sans-IO)",
                    path.display()
                );
            }
        }
    }
}

/// A person's data in a test (a harness they added, a grant naming it) may name any agent; the
/// test files and the `#[cfg(test)]` tails are not working code.
#[test]
fn d1_no_crate_names_a_harness() {
    for (dir, _) in LAYERS {
        let src = crates_dir().join(dir).join("src");
        for (path, code) in working_code(dir) {
            if test_file(&src, &path) {
                continue;
            }
            let lower = code.to_lowercase();
            for harness in HARNESS_WORDS {
                assert!(
                    !lower.contains(harness),
                    "{}: names {harness} (D1)",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn no_dependency_is_renamed() {
    for (dir, _) in LAYERS {
        for (name, value) in dependencies(dir) {
            let renamed = value
                .as_table()
                .is_some_and(|table| table.contains_key("package"));
            assert!(
                !renamed,
                "{dir} renames {name}: name a dependency as its package is named"
            );
        }
    }
}

/// C2's bound: lines of working code in one file, blank lines and comments not counted.
const MOST_LINES: usize = 300;

/// Every `.rs` file under `dir`, build output (`target/`) left out.
fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                rust_files(&path, found);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// The lines of working code: neither blank nor a comment.
fn working_lines(text: &str) -> usize {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .count()
}

#[test]
fn c2_no_source_file_is_over_300_lines() {
    let workspace = crates_dir().join("..").canonicalize().unwrap();
    let mut files = Vec::new();
    for dir in ["crates", "benches", "fuzz"] {
        let dir = workspace.join(dir);
        if dir.is_dir() {
            rust_files(&dir, &mut files);
        }
    }
    let over: Vec<String> = files
        .iter()
        .filter_map(|path| {
            let lines = working_lines(&std::fs::read_to_string(path).unwrap());
            let shown = path.strip_prefix(&workspace).unwrap_or(path);
            (lines > MOST_LINES).then(|| format!("{}: {lines}", shown.display()))
        })
        .collect();
    assert!(files.len() > 100, "the sources were found: {}", files.len());
    assert!(
        over.is_empty(),
        "C2, split by responsibility:\n{}",
        over.join("\n")
    );
}
