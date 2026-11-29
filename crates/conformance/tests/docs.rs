//! The documentation's examples held to what they show (map LXD-010): every fenced `json`,
//! `jsonl` and `toml` block of the docs (`site/content/docs/*.md`, `docs/*.md`) names in its info
//! string what it is, and is checked as that, so a page cannot drift from the wire it documents.
//! An example that does not hold, and a block that names nothing this test knows, fail it.
//!
//! What a fence may say after its language:
//!
//! - `json acp-v2` (or `acp-v1`): one JSON-RPC message, against the official ACP schema of that
//!   version by its method's type (D3), with our methods, `_meta` keys and error data held to
//!   `ai.localix.schema.json` (`localixd_conformance::message_mismatches`). Who sent it comes
//!   from its method; a response names the method it answers: `json acp-v2 session/new`.
//! - `json acp-v2 <Shape>`: a value against that schema's `$defs/<Shape>` (a name that starts
//!   with a capital letter).
//! - `jsonl acp-v2` (or `acp-v1`): a conversation, one message a line, each response matched to
//!   the request of its id that came the other way.
//! - `json localix <Shape>` or `json localix ai.localix/<key>`: a value against the contract's
//!   shape, or the shape under that `_meta` key.
//! - `json link <shape>`: what the link's HTTP and control frames carry (`docs/link.rs`).
//! - `json interop <pointer>`: the value at that JSON Pointer of the end-to-end interop vectors
//!   (`crates/e2e/tests/fixtures/interop.json`), exactly.
//! - `toml harnesses`, `toml daemon`, `toml access`: the file of that name, read by
//!   `localixd-config` as the daemon reads it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

#[path = "docs/fences.rs"]
mod fences;
#[path = "docs/link.rs"]
mod link;

use fences::Block;
use localixd_conformance::{
    Direction, Version, acp_shape_mismatches, localix_shape_mismatches, message_mismatches, sender,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The repository's root, two folders above this crate.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The ACP version a kind names.
fn version_of(kind: &str) -> Option<Version> {
    match kind {
        "acp-v1" => Some(Version::V1),
        "acp-v2" => Some(Version::V2),
        _ => None,
    }
}

const fn other_way(direction: Direction) -> Direction {
    match direction {
        Direction::ToDaemon => Direction::FromDaemon,
        Direction::FromDaemon => Direction::ToDaemon,
    }
}

fn parsed(text: &str) -> Result<Value, Vec<String>> {
    serde_json::from_str(text).map_err(|error| vec![format!("not JSON: {error}")])
}

/// One message; `answering` the method of the request a response answers.
fn one_message(version: Version, message: &Value, answering: Option<&str>) -> Vec<String> {
    let (direction, answering) = match (message["method"].as_str(), answering) {
        (Some(method), _) => match sender(version, method) {
            Some(direction) => (direction, None),
            None => return vec![format!("{method}: no side sends it in this version")],
        },
        (None, Some(method)) => match sender(version, method) {
            Some(direction) => (other_way(direction), Some(method)),
            None => return vec![format!("{method}: no side sends it in this version")],
        },
        (None, None) => return vec!["a response names the method it answers".to_owned()],
    };
    message_mismatches(version, direction, message, answering)
}

/// A conversation: each line a message, each response matched to the latest request of its id
/// that went the other way.
fn conversation(version: Version, text: &str) -> Vec<String> {
    let mut asked: Vec<(Direction, Value, String)> = Vec::new();
    let mut found = Vec::new();
    for (index, line) in text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
    {
        let at = |what: String| format!("line {}: {what}", index + 1);
        let message = match parsed(line) {
            Ok(message) => message,
            Err(errors) => {
                found.extend(errors.into_iter().map(at));
                continue;
            }
        };
        let answering = if let Some(method) = message["method"].as_str() {
            if let (Some(direction), false) = (sender(version, method), message["id"].is_null()) {
                asked.push((direction, message["id"].clone(), method.to_owned()));
            }
            None
        } else {
            let place = asked.iter().rposition(|(_, id, _)| *id == message["id"]);
            place.map(|place| asked.remove(place).2)
        };
        if message["method"].is_null() && answering.is_none() {
            found.push(at("a response to no request above it".to_owned()));
            continue;
        }
        let errors = one_message(version, &message, answering.as_deref());
        found.extend(errors.into_iter().map(at));
    }
    found
}

/// What is wrong with one block, by what its fence says it is.
fn check(block: &Block) -> Vec<String> {
    let kind = block.info.first().map_or("", String::as_str);
    let arg = block.info.get(1).map(String::as_str);
    match (block.lang.as_str(), version_of(kind), arg) {
        ("jsonl", Some(version), None) => conversation(version, &block.body),
        ("json", Some(version), Some(name)) if name.starts_with(char::is_uppercase) => {
            parsed(&block.body).map_or_else(
                |errors| errors,
                |value| {
                    acp_shape_mismatches(version, name, &value)
                        .unwrap_or_else(|| vec![format!("ACP has no shape {name}")])
                },
            )
        }
        ("json", Some(version), answering) => parsed(&block.body)
            .map_or_else(|errors| errors, |m| one_message(version, &m, answering)),
        ("json", None, Some(name)) if kind == "localix" => parsed(&block.body).map_or_else(
            |errors| errors,
            |value| {
                localix_shape_mismatches(name, &value)
                    .unwrap_or_else(|| vec![format!("the contract has no shape or key {name}")])
            },
        ),
        ("json", None, Some(pointer)) if kind == "interop" => interop(pointer, &block.body),
        ("json", None, Some(shape)) if kind == "link" => link::check(shape, &block.body),
        ("toml", None, None) => link::config(kind, &block.body),
        (lang, ..) => vec![format!(
            "a {lang} block names what it is: {:?} is no kind this test knows",
            block.info
        )],
    }
}

/// The block is exactly the interop vectors' value at `pointer`.
fn interop(pointer: &str, body: &str) -> Vec<String> {
    let path = root().join("crates/e2e/tests/fixtures/interop.json");
    let vectors: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    match (parsed(body), vectors.pointer(pointer)) {
        (Err(errors), _) => errors,
        (Ok(_), None) => vec![format!("the vectors have nothing at {pointer}")],
        (Ok(value), Some(kept)) if value == *kept => Vec::new(),
        (Ok(_), Some(kept)) => vec![format!("the vectors hold {kept} at {pointer}")],
    }
}

/// Where the pages are: the site's docs (what people read at localixd.localix.ai/docs) and the
/// repository's own (`docs/development.md`).
const DOCS: [&str; 2] = ["site/content/docs", "docs"];

/// Every checked block of every page, and what is wrong with each.
fn every_block() -> (usize, Vec<String>) {
    let mut pages: Vec<PathBuf> = DOCS
        .iter()
        .flat_map(|folder| {
            let folder = root().join(folder);
            std::fs::read_dir(&folder)
                .unwrap_or_else(|error| panic!("{}: {error}", folder.display()))
                .map(|entry| entry.unwrap().path())
                .collect::<Vec<_>>()
        })
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    pages.sort();
    let mut checked = 0;
    let mut failures = Vec::new();
    for page in pages {
        let name = page
            .strip_prefix(root())
            .unwrap_or(&page)
            .to_string_lossy()
            .into_owned();
        let text = std::fs::read_to_string(&page).unwrap();
        for block in fences::blocks(&text) {
            if !["json", "jsonl", "toml"].contains(&block.lang.as_str()) {
                continue;
            }
            checked += 1;
            for failure in check(&block) {
                failures.push(format!("{name}:{}: {failure}", block.line));
            }
        }
    }
    (checked, failures)
}

#[test]
fn every_example_in_the_docs_holds() {
    let (checked, failures) = every_block();
    assert!(
        failures.is_empty(),
        "{} of {checked} examples do not hold:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(
        checked >= 80,
        "{checked} examples: the check is not vacuous"
    );
}

/// The check refuses what it must: a wrong field, a malformed key of ours, a response with no
/// method, a request with no side, an unknown kind, a wrong link frame, a key a file does not take.
#[test]
fn a_wrong_example_fails() {
    let block = |lang: &str, info: &str, body: &str| Block {
        line: 1,
        lang: lang.to_owned(),
        info: info.split_whitespace().map(str::to_owned).collect(),
        body: body.to_owned(),
    };
    let new =
        r#"{"jsonrpc":"2.0","id":1,"method":"session/new","params":{"cwd":3,"mcpServers":[]}}"#;
    let pick = r#"{"id":"Not An Id"}"#;
    let answer = r#"{"jsonrpc":"2.0","id":1,"result":{}}"#;
    let refused = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32003,"message":"no","data":{"reason":"maybe"}}}"#;
    let wrong = [
        block("json", "acp-v2", new),
        block("json", "localix ai.localix/harness", pick),
        block("json", "acp-v2", answer),
        block("json", "acp-v2 session/new", refused),
        block(
            "json",
            "acp-v2",
            r#"{"jsonrpc":"2.0","id":1,"method":"nothing/here"}"#,
        ),
        block("jsonl", "acp-v2", answer),
        block("json", "acp-v3", answer),
        block("json", "", "{}"),
        block("json", "link open", r#"{"open":"short"}"#),
        block("json", "interop /keys/browser", r#""00""#),
        block("toml", "harnesses", "[[harness]]\nid = \"x\"\nwhat = 1\n"),
    ];
    for block in &wrong {
        assert_ne!(check(block), Vec::<String>::new(), "{block:?} passed");
    }
    let right = block("json", "acp-v2 session/close", answer);
    assert_eq!(check(&right), Vec::<String>::new());
}
