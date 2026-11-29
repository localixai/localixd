//! The route's own rules (`src/route.rs`): no two families claim one method, every method a
//! family claims has its access row (the gate never meets a method it cannot decide, S1) and is
//! one the protocol tables name, and a method nobody claims is `-32601`. A helper adding a
//! family's method is held to them at once.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a broken rule is the test's failure"
)]

use localixd_contracts::protocol::{
    AGENT_ACCESS_V2, AGENT_METHODS_V2, EXTENSION_ACCESS, EXTENSION_METHODS_V2, row,
};
use localixd_core::route::{Call, Family, Parsed};
use localixd_core::{access, files, git, host, index, protocol, sessions};
use serde_json::{Value, json};

/// Every method name the protocol tables know a client may send.
fn every_method() -> Vec<&'static str> {
    AGENT_METHODS_V2
        .iter()
        .chain(EXTENSION_METHODS_V2)
        .map(|(name, _)| *name)
        .collect()
}

/// Which families claim `method`.
fn claimants(method: &str) -> Vec<&'static str> {
    fn mine<F: Family>(method: &str) -> bool {
        matches!(F::parse(method, Value::Null), Parsed::Mine(_))
    }
    let mut found = Vec::new();
    for (family, claims) in [
        ("protocol", mine::<protocol::Call>(method)),
        ("sessions", mine::<sessions::Call>(method)),
        ("index", mine::<index::Call>(method)),
        ("access", mine::<access::Call>(method)),
        ("files", mine::<files::Call>(method)),
        ("git", mine::<git::Call>(method)),
        ("host", mine::<host::Call>(method)),
    ] {
        if claims {
            found.push(family);
        }
    }
    found
}

#[test]
fn no_two_families_claim_one_method_and_each_claimed_one_has_its_access_row() {
    let mut claimed = 0;
    for method in every_method() {
        let found = claimants(method);
        assert!(found.len() <= 1, "{method} is claimed by {found:?}");
        if found.is_empty() {
            continue;
        }
        claimed += 1;
        let gated = row(AGENT_ACCESS_V2, method).or_else(|| row(EXTENSION_ACCESS, method));
        assert!(gated.is_some(), "{method} is served but has no access row");
    }
    assert!(claimed >= 2, "initialize and session/new are served");
}

#[test]
fn a_claimed_method_is_parsed_back_to_its_name() {
    let initialize = json!({ "protocolVersion": 2, "capabilities": {}, "info": { "name": "t", "version": "0" } });
    assert_eq!(
        Call::parse("initialize", initialize).unwrap().method(),
        "initialize"
    );
    let new = json!({ "cwd": "/work", "mcpServers": [] });
    assert_eq!(
        Call::parse("session/new", new).unwrap().method(),
        "session/new"
    );
}

#[test]
fn a_method_nobody_claims_is_method_not_found_and_bad_params_are_invalid_params() {
    for method in ["", "session/nonsense", "_ai.localix/nothing", "initialize/"] {
        let error = Call::parse(method, json!({})).unwrap_err();
        assert_eq!(i32::from(error.code), -32601, "{method}");
    }
    let error = Call::parse("session/new", json!({ "cwd": 3 })).unwrap_err();
    assert_eq!(i32::from(error.code), -32602);
}
