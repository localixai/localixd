//! Detection at the start over this machine's real files (the Bun daemon's `detected.test.ts`):
//! from the registry's cache only, with no network; an npm global install found through its
//! link, with the icon the cache holds; nothing found without a cache, and never a build the
//! daemon unpacked into its own home.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use localixd::registry::{detected_at_start, write_cache};
use localixd_registry::cache::{CachedIcon, RegistryCache};
use localixd_registry::parse_entry;
use serde_json::{Value, json};

const ICON: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"><path d=\"M0 0h16v16z\"/></svg>";

fn npx_entry() -> Value {
    json!({
        "id": "example-agent", "name": "Example Agent", "version": "1.2.3", "description": "An agent for the tests",
        "icon": "https://r.example/icon.svg",
        "distribution": { "npx": { "package": "@example/agent@1.2.3", "args": ["--acp"] } },
    })
}

/// An npm global install of the entry's package, as real files and a real link; its bin folder.
fn install_globally(root: &Path) -> PathBuf {
    let package = root.join("lib/node_modules/@example/agent");
    std::fs::create_dir_all(package.join("bin")).unwrap();
    std::fs::write(package.join("bin/run.js"), "#!/usr/bin/env node\n").unwrap();
    std::fs::write(
        package.join("package.json"),
        json!({ "name": "@example/agent", "bin": { "example": "bin/run.js" } }).to_string(),
    )
    .unwrap();
    std::fs::create_dir(root.join("bin")).unwrap();
    std::os::unix::fs::symlink(
        "../lib/node_modules/@example/agent/bin/run.js",
        root.join("bin/example"),
    )
    .unwrap();
    root.join("bin")
}

fn cache(entries: &[Value], icons: BTreeMap<String, CachedIcon>) -> RegistryCache {
    RegistryCache {
        url: "https://r.example/registry.json".to_owned(),
        fetched_at: "2026-11-28T00:00:00.000Z".to_owned(),
        entries: entries
            .iter()
            .map(|entry| parse_entry(entry).unwrap())
            .collect(),
        icons,
    }
}

fn env(path: &Path) -> BTreeMap<String, String> {
    [("PATH".to_owned(), path.display().to_string())].into()
}

#[tokio::test(flavor = "multi_thread")]
async fn with_no_cache_nothing_is_found_with_one_the_install_is_found_with_its_icon() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let home = root.join("home");
    std::fs::create_dir(&home).unwrap();
    let bin = install_globally(&root);
    assert_eq!(detected_at_start(&home, &env(&bin)).await, vec![]);
    let icons = [(
        "example-agent".to_owned(),
        CachedIcon {
            from: "https://r.example/icon.svg".to_owned(),
            svg: ICON.to_owned(),
        },
    )]
    .into();
    write_cache(&home, &cache(&[npx_entry()], icons)).unwrap();
    let found = detected_at_start(&home, &env(&bin)).await;
    let written = serde_json::to_value(&found).unwrap();
    let command = bin.join("example").display().to_string();
    assert_eq!(written[0]["argv"], json!([command, "--acp"]));
    assert_eq!(written[0]["requires"], json!([{ "command": command }]));
    assert_eq!(written[0]["icon"], json!(ICON));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_build_the_daemon_unpacked_into_its_own_home_is_not_found_again() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().canonicalize().unwrap().join("home");
    let build = home.join("agents/example-agent/1.2.3/example-agent");
    std::fs::create_dir_all(build.parent().unwrap()).unwrap();
    std::fs::write(&build, "build").unwrap();
    std::fs::set_permissions(&build, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut entry = npx_entry();
    let every: serde_json::Map<String, Value> = localixd_registry::Platform::ALL
        .iter()
        .map(|platform| {
            (
                platform.as_str().to_owned(),
                json!({ "archive": "https://e.example/a.tgz", "cmd": "./example-agent" }),
            )
        })
        .collect();
    entry["distribution"] = json!({ "binary": every });
    write_cache(&home, &cache(&[entry], BTreeMap::new())).unwrap();
    assert_eq!(
        detected_at_start(&home, &env(build.parent().unwrap())).await,
        vec![]
    );
}
