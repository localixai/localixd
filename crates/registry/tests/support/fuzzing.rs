//! What each fuzz target holds of its parser (V5), one function per target, shared by the
//! targets in `fuzz/fuzz_targets/registry_*.rs` (which take this file by path) and by `props`,
//! which runs them on stable over the corpora and over random text. Whatever the bytes: nothing
//! panics, an entry or a cache that reads writes back to what reads the same, and what an entry
//! becomes stays inside its folder.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a property's failure is a panic, which the fuzzer catches"
)]

use localixd_registry::archive::{archive_kind, check_listing, unsafe_name};
use localixd_registry::cache::RegistryCache;
use localixd_registry::definition::{InstallPlan, definition_for};
use localixd_registry::names::{PackageKind, is_npm_name, npm_name, pinned_package, pypi_name};
use localixd_registry::{Platform, parse_entry, parse_registry, shim_paths};

fn text(data: &[u8]) -> Option<&str> {
    std::str::from_utf8(data).ok()
}

/// The registry's JSON: every entry that reads writes back as itself, and becomes a plan or a
/// refusal on every platform; a build's command lies inside its own folder.
pub(crate) fn registry_entries(data: &[u8]) {
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(data) else {
        return;
    };
    let Ok(parsed) = parse_registry(&json) else {
        return;
    };
    for entry in &parsed.entries {
        let written = serde_json::to_value(entry).unwrap();
        assert_eq!(
            parse_entry(&written).as_ref(),
            Ok(entry),
            "an entry reads back as itself"
        );
        for platform in Platform::ALL.into_iter().map(Some).chain([None]) {
            if let Ok(InstallPlan::Binary(plan)) =
                definition_for(entry, platform, "/home/me/.localixd/agents")
            {
                let command = plan.definition.argv.args()[0].as_str();
                assert!(
                    command.starts_with(&format!("{}/", plan.dir)),
                    "{command} in {}",
                    plan.dir
                );
                assert!(plan.dir.starts_with("/home/me/.localixd/agents/"));
                assert!(!plan.dir.contains("/../") && !plan.dir.ends_with("/.."));
            }
        }
    }
}

/// `registry.cache.json`: a cache that reads writes back to text that reads the same.
pub(crate) fn registry_cache(data: &[u8]) {
    let Some(cache) = text(data).and_then(RegistryCache::parse) else {
        return;
    };
    assert_eq!(
        RegistryCache::parse(&cache.print()),
        Some(cache),
        "a cache reads back as itself"
    );
}

/// A package spec, an archive's address and its listing: a pinned spec stays as it is pinned,
/// names are names.
pub(crate) fn registry_names(data: &[u8]) {
    let Some(text) = text(data) else {
        return;
    };
    for kind in [PackageKind::Npx, PackageKind::Uvx] {
        if let Ok(pinned) = pinned_package(text, "1.0.0", kind) {
            assert_eq!(
                pinned_package(&pinned, "9.9.9", kind),
                Ok(pinned.clone()),
                "pinned once is pinned"
            );
        }
    }
    if let Some(name) = npm_name(text) {
        assert!(is_npm_name(name));
    }
    assert!(text.starts_with(pypi_name(text)));
    drop(archive_kind(text));
    if unsafe_name(text) {
        assert!(check_listing(text, usize::MAX).is_err() || text.contains('\n'));
    }
    drop(check_listing(text, 100));
}

/// A shim's text: every path named is absolute and through `node_modules`.
pub(crate) fn registry_shim(data: &[u8]) {
    let Some(text) = text(data) else {
        return;
    };
    for path in shim_paths(text, "/home/me/pnpm") {
        assert!(path.starts_with('/'), "{path}");
        assert!(path.contains("/node_modules/"), "{path}");
    }
}

/// A target's property.
pub(crate) type Property = fn(&[u8]);

/// Every target, by its corpus folder's name.
pub(crate) const TARGETS: [(&str, Property); 4] = [
    ("registry_entries", registry_entries),
    ("registry_cache", registry_cache),
    ("registry_names", registry_names),
    ("registry_shim", registry_shim),
];
