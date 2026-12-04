//! Which adapters the daemon adds: the registry lists it, nothing of its id is here yet, and the
//! agent it speaks for is on PATH.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

#[path = "support/entries.rs"]
#[allow(dead_code, reason = "each test file uses part of the support")]
mod entries;

use std::collections::BTreeMap;

use entries::{entry, npx_with};
use localixd_registry::adapters::{Adapter, Here, Job, plan, spec};
use serde_json::json;

fn adapter(harness: &str, command: &str) -> Adapter {
    Adapter {
        harness: harness.to_owned(),
        command: command.to_owned(),
        package: format!("@example/{harness}"),
        limits: None,
        subagents: None,
        bind: None,
    }
}

fn ids(jobs: &[Job<'_>]) -> Vec<String> {
    jobs.iter()
        .map(|job| match job {
            Job::Install(adapter, _) => format!("install {}", adapter.harness),
            Job::Upgrade(adapter, entry) => {
                format!("upgrade {} to {}", adapter.harness, entry.version.as_str())
            }
        })
        .collect()
}

#[test]
fn installs_an_adapter_whose_agent_is_on_path_and_upgrades_one_npm_left_behind() {
    let adapters = [
        adapter("first-acp", "first"),
        adapter("second-acp", "second"),
        adapter("third-acp", "third"),
        adapter("fourth-acp", "fourth"),
        adapter("fifth-acp", "fifth"),
        adapter("unlisted-acp", "first"),
    ];
    let listed = |id: &str| entry(&npx_with(&json!({ "id": id, "version": "2.0.0" })));
    let entries = [
        "first-acp",
        "second-acp",
        "third-acp",
        "fourth-acp",
        "fifth-acp",
    ]
    .map(listed);
    let at = |package: Option<&str>| Here {
        package: package.map(str::to_owned),
    };
    let here: BTreeMap<String, Here> = [
        ("second-acp".to_owned(), at(None)),
        ("fourth-acp".to_owned(), at(Some("1.9.0"))),
        ("fifth-acp".to_owned(), at(Some("2.0.0"))),
    ]
    .into();
    let on_path = |command: &str| command != "third";
    assert_eq!(
        ids(&plan(&adapters, &entries, &here, on_path)),
        ["install first-acp", "upgrade fourth-acp to 2.0.0"],
        "one of the person's own is never touched, one at the registry's version is kept"
    );
}

#[test]
fn does_nothing_with_no_registry() {
    let adapters = [adapter("first-acp", "first")];
    assert_eq!(plan(&adapters, &[], &BTreeMap::new(), |_| true).len(), 0);
}

#[test]
fn installs_the_package_at_the_version_the_registry_lists() {
    let listed = entry(&npx_with(
        &json!({ "id": "first-acp", "version": "0.113.0" }),
    ));
    assert_eq!(
        spec(&adapter("first-acp", "first"), &listed),
        "@example/first-acp@0.113.0"
    );
}
