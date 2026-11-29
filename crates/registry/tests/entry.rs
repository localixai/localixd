//! Entries and what each becomes: an entry read and checked, the definition it makes on this
//! machine, and the registry's cache read and written (its I/O is the shell's).

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

#[path = "support/entries.rs"]
#[allow(dead_code, reason = "each test file uses part of the support")]
mod entries;

use entries::{DIGEST, entry, entry_with, npx_json, npx_with, target};
use localixd_registry::cache::{CachedIcon, RegistryCache};
use localixd_registry::definition::{InstallPlan, PlanError, definition_for};
use localixd_registry::{Platform, parse_entry, parse_registry};
use serde_json::{Value, json};

const ROOT: &str = "/opt/agents";
/// How `harness add` says an npm package is installed.
const NPM: &str = "npm package, SHA-512 checked, run with node";

#[test]
fn keeps_the_fields_it_uses_and_drops_the_ones_it_does_not_know() {
    let digest = "A".repeat(64);
    let parsed = entry(&npx_with(&json!({
        "license": "MIT",
        "authors": ["Someone"],
        "somethingNew": { "nested": true },
        "distribution": {
            "npx": { "package": "@example/agent@1.2.3", "args": ["--acp"] },
            "binary": {
                "darwin-aarch64": { "archive": "https://example.com/a.tar.gz", "cmd": "./a", "sha256": digest },
                "plan9-mips": { "archive": "whatever" },
            },
        },
    })));
    let written = serde_json::to_value(&parsed).unwrap();
    assert!(written.get("license").is_none() && written.get("somethingNew").is_none());
    let binary = parsed.distribution.binary.as_ref().unwrap();
    assert_eq!(
        binary.keys().copied().collect::<Vec<_>>(),
        vec![Platform::DarwinAarch64]
    );
    assert_eq!(
        binary[&Platform::DarwinAarch64]
            .sha256
            .as_ref()
            .unwrap()
            .as_hex(),
        "a".repeat(64)
    );
}

#[test]
fn refuses_what_it_cannot_take() {
    let bad: [(&str, Value); 8] = [
        (
            "a version that is not x.y.z",
            npx_with(&json!({ "version": "latest" })),
        ),
        (
            "a version that would climb folders",
            npx_with(&json!({ "version": "1.2.3/../../x" })),
        ),
        ("no distribution", npx_with(&json!({ "distribution": {} }))),
        ("an empty name", npx_with(&json!({ "name": "" }))),
        (
            "an environment name that is not one",
            npx_with(
                &json!({ "distribution": { "npx": { "package": "a@1.0.0", "env": { "A=B": "x" } } } }),
            ),
        ),
        (
            "an archive not on https",
            npx_with(
                &json!({ "distribution": { "binary": { "linux-x86_64": { "archive": "http://example.com/a.tar.gz", "cmd": "./a" } } } }),
            ),
        ),
        (
            "a checksum that is not one",
            npx_with(
                &json!({ "distribution": { "binary": { "linux-x86_64": { "archive": "https://example.com/a", "cmd": "./a", "sha256": "abc" } } } }),
            ),
        ),
        (
            "args that are not strings",
            npx_with(&json!({ "distribution": { "npx": { "package": "a", "args": [1] } } })),
        ),
    ];
    for (what, json) in bad {
        assert!(parse_entry(&json).is_err(), "took {what}");
    }
}

#[test]
fn sets_a_bad_entry_aside_with_its_reason_and_keeps_the_rest() {
    let parsed = parse_registry(&json!({
        "version": "1.0.0",
        "agents": [npx_json(), { "id": "broken", "name": "Broken" }, "not even an object"],
    }))
    .unwrap();
    let ids: Vec<&str> = parsed
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(ids, vec!["example-agent"]);
    let refused: Vec<&str> = parsed
        .refused
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(refused, vec!["broken", "?"]);
    assert!(parsed.refused[0].problem.contains("version"));
    let none = parse_registry(&json!({ "agents": "none" })).unwrap_err();
    assert!(none.to_string().contains("not a list of agents"));
}

#[test]
fn an_npm_package_is_its_package_pinned_to_the_entrys_version_never_npx() {
    let plan = definition_for(&entry(&npx_json()), Some(Platform::DarwinAarch64), ROOT).unwrap();
    assert_eq!(plan.kind(), NPM);
    let InstallPlan::Npm { package, .. } = plan else {
        panic!("not an npm package");
    };
    assert_eq!(package.name, "@example/agent");
    assert_eq!(package.version.as_str(), "1.2.3");
}

#[test]
fn a_package_only_on_the_python_index_is_refused_saying_why() {
    let refused = definition_for(
        &entry_with(&json!({}), None, Some("example-agent")),
        Some(Platform::LinuxX86_64),
        ROOT,
    )
    .unwrap_err();
    assert!(matches!(refused, PlanError::PythonOnly { .. }), "{refused}");
    assert!(refused.to_string().contains("no pinned hash"), "{refused}");
}

#[test]
fn the_build_for_this_platform_first_its_command_an_absolute_path_in_its_folder() {
    let entry = entry_with(
        &json!({
            "darwin-aarch64": target("https://example.com/mac-arm.tar.gz", Some(DIGEST)),
            "linux-x86_64": target("https://example.com/linux.tar.gz", Some(DIGEST)),
        }),
        Some("example-agent@1.2.3"),
        None,
    );
    let InstallPlan::Binary(plan) =
        definition_for(&entry, Some(Platform::LinuxX86_64), ROOT).unwrap()
    else {
        panic!("not a build");
    };
    assert_eq!(plan.target.archive, "https://example.com/linux.tar.gz");
    assert_eq!(plan.dir, "/opt/agents/example-agent/1.2.3");
    let written = serde_json::to_value(&plan.definition).unwrap();
    assert_eq!(
        written["argv"],
        json!(["/opt/agents/example-agent/1.2.3/bin/agent", "acp"])
    );
    assert!(written.get("requires").is_none());
    assert_eq!(
        definition_for(&entry, Some(Platform::DarwinX86_64), ROOT)
            .unwrap()
            .kind(),
        NPM
    );
}

#[test]
fn a_build_without_a_checksum_is_passed_over_for_a_package_or_refused() {
    let with_npx = entry_with(
        &json!({ "darwin-aarch64": target("https://example.com/a.zip", None) }),
        Some("example-agent"),
        None,
    );
    let plan = definition_for(&with_npx, Some(Platform::DarwinAarch64), ROOT).unwrap();
    assert_eq!(plan.kind(), NPM);
    assert!(plan.notes().join(",").contains("no checksum"));
    let alone = entry_with(
        &json!({ "darwin-aarch64": target("https://example.com/a.zip", None) }),
        None,
        None,
    );
    let refused = definition_for(&alone, Some(Platform::DarwinAarch64), ROOT).unwrap_err();
    assert!(refused.to_string().contains("no checksum"));
}

#[test]
fn on_musl_never_the_glibc_build_a_package_instead_or_nothing() {
    let glibc = json!({ "linux-x86_64": target("https://example.com/linux.tar.gz", Some(DIGEST)) });
    let musl = Some(Platform::LinuxX86_64Musl);
    let with_npx = definition_for(&entry_with(&glibc, Some("x@1.0.0"), None), musl, ROOT).unwrap();
    assert_eq!(with_npx.kind(), NPM);
    assert!(with_npx.notes().join(",").contains("no musl build"));
    let refused = definition_for(&entry_with(&glibc, None, None), musl, ROOT).unwrap_err();
    assert!(refused.to_string().contains("no musl build"));
    let mut both = glibc;
    both["linux-x86_64-musl"] = target("https://example.com/musl.tar.gz", Some(DIGEST));
    let InstallPlan::Binary(plan) =
        definition_for(&entry_with(&both, None, None), musl, ROOT).unwrap()
    else {
        panic!("not a build");
    };
    assert_eq!(plan.target.archive, "https://example.com/musl.tar.gz");
}

#[test]
fn refuses_an_id_that_is_not_a_harness_id_a_command_outside_its_folder_a_relative_root() {
    let odd = entry(&npx_with(&json!({ "id": "Example_Agent" })));
    let refused = definition_for(&odd, Some(Platform::LinuxX86_64), ROOT).unwrap_err();
    assert!(refused.to_string().contains("not a harness id"));
    let mut climbing = target("https://example.com/a.tar.gz", Some(DIGEST));
    climbing["cmd"] = json!("../../bin/sh");
    let out = entry_with(&json!({ "linux-x86_64": climbing }), None, None);
    let refused = definition_for(&out, Some(Platform::LinuxX86_64), ROOT).unwrap_err();
    assert!(refused.to_string().contains("outside its own folder"));
    let relative = definition_for(&entry(&npx_json()), None, "agents").unwrap_err();
    assert!(relative.to_string().contains("absolute"));
}

#[test]
fn the_cache_reads_back_what_it_wrote_and_leaves_out_what_no_longer_reads() {
    assert_eq!(RegistryCache::parse("{ not json"), None);
    let cache = RegistryCache {
        url: "https://r.example/registry.json".to_owned(),
        fetched_at: "now".to_owned(),
        entries: vec![entry(&npx_json())],
        icons: [(
            "example-agent".to_owned(),
            CachedIcon {
                from: "https://r.example/i.svg".to_owned(),
                svg: "<svg/>".to_owned(),
            },
        )]
        .into(),
    };
    assert_eq!(RegistryCache::parse(&cache.print()), Some(cache));
    let damaged = json!({ "url": "u", "fetchedAt": "x", "entries": [npx_json(), { "id": "bad" }], "icons": {} });
    let read = RegistryCache::parse(&damaged.to_string()).unwrap();
    assert_eq!(read.entries.len(), 1);
    let unknown = json!({ "url": "u", "fetchedAt": "x", "entries": [], "icons": {}, "more": 1 });
    assert_eq!(RegistryCache::parse(&unknown.to_string()), None);
}

#[test]
fn an_icon_is_kept_while_its_address_stays() {
    let with_icon = entry(&npx_with(&json!({ "icon": "https://r.example/icon.svg" })));
    let icon = CachedIcon {
        from: "https://r.example/icon.svg".to_owned(),
        svg: "<svg/>".to_owned(),
    };
    let mut kept = RegistryCache::refreshed(None, "u", "t".to_owned(), vec![with_icon.clone()]);
    kept.icons.insert("example-agent".to_owned(), icon);
    let again = RegistryCache::refreshed(Some(&kept), "u", "t".to_owned(), vec![with_icon]);
    assert_eq!(again.icons.len(), 1);
    let moved = entry(&npx_with(
        &json!({ "icon": "https://r.example/icon-2.svg" }),
    ));
    let after = RegistryCache::refreshed(Some(&kept), "u", "t".to_owned(), vec![moved]);
    assert!(after.icons.is_empty());
}
