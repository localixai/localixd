//! Registry entries for the tests, under made-up ids.

use localixd_registry::{Entry, parse_entry};
use serde_json::{Value, json};

/// An npx entry, as the registry writes one.
pub(crate) fn npx_json() -> Value {
    json!({
        "id": "example-agent",
        "name": "Example Agent",
        "version": "1.2.3",
        "description": "An agent for the tests",
        "distribution": { "npx": { "package": "@example/agent@1.2.3", "args": ["--acp"] } },
    })
}

pub(crate) const DIGEST: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// `json` read as an entry; the test's own data, so it must read.
pub(crate) fn entry(json: &Value) -> Entry {
    parse_entry(json).unwrap()
}

/// `npx_json` with `changes` over it.
pub(crate) fn npx_with(changes: &Value) -> Value {
    let mut entry = npx_json();
    for (key, value) in changes.as_object().unwrap() {
        entry[key] = value.clone();
    }
    entry
}

/// An entry with binary builds and, when given, npx and uvx packages.
pub(crate) fn entry_with(binary: &Value, npx: Option<&str>, uvx: Option<&str>) -> Entry {
    let mut distribution = json!({ "binary": binary });
    if let Some(npx) = npx {
        distribution["npx"] = json!({ "package": npx });
    }
    if let Some(uvx) = uvx {
        distribution["uvx"] = json!({ "package": uvx, "args": ["serve"] });
    }
    entry(&npx_with(&json!({ "distribution": distribution })))
}

/// A build at `archive` running `./bin/agent acp`, with `sha256` when given.
pub(crate) fn target(archive: &str, sha256: Option<&str>) -> Value {
    let mut target = json!({ "archive": archive, "cmd": "./bin/agent", "args": ["acp"] });
    if let Some(digest) = sha256 {
        target["sha256"] = json!(digest);
    }
    target
}
