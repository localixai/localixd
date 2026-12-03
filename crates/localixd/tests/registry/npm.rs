//! `localixd harness add <registry id>` for an agent the registry lists only as an npm package:
//! its tarball checked against the SHA-512 integrity npm gives, its dependencies installed by the
//! person's own `npm` (each checked by npm against its registry's integrity, no install script
//! run, the lockfile kept), run with the person's own `node`, changed by a `harnesses.toml` entry
//! that `extends` it, and removed; a dependency npm refuses leaves nothing (the other refusals
//! are `npm_refused.rs`). A harness not added is unknown: the daemon has none of its own. Over a
//! registry file of the person's own and an npm registry on this machine
//! (`LOCALIXD_NPM_REGISTRY`), with this machine's real `node` and `npm`.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use localixd::added::{add, remove};
use localixd::boot::harnesses;
use localixd::install::Limits;
use localixd_config::resolve::{HarnessState, ResolvedHarness};
use localixd_harness::definition::Arg;
use serde_json::json;
use sha2::{Digest as _, Sha512};

use super::server::serve_with;
use super::tar::{Member, tar_gz};

/// The agent's script: says it started, the program bound for it, and what its dependency said.
const SCRIPT: &str = r"const fs = require('fs');
const path = require('path');
const sdk = path.join(__dirname, '..', 'node_modules', 'example-sdk', 'said.txt');
const said = fs.existsSync(sdk) ? fs.readFileSync(sdk, 'utf8').trim() : 'no-sdk';
console.log(['agent-started', process.env.EXAMPLE_CLI || '-', said].join(' '));
";

const ADDED: &str = "added example-acp 2.12.1 (npm package, SHA-512 checked, run with node)";

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// This machine's `node` or `npm`, from the test's own PATH: these tests need Node.js with npm.
fn real(command: &str) -> PathBuf {
    let path = std::env::var("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|folder| folder.join(command))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("these tests need {command} on PATH (Node.js with npm)"))
}

/// A folder of commands: a fake `example`, a program the agent drives, and links to this
/// machine's `node` and `npm` when asked for.
pub(crate) fn commands(folder: &Path, node: bool, npm: bool) -> PathBuf {
    let bin = folder.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    executable(&bin.join("example"), "#!/bin/sh\necho 1.0.0\n");
    for (wanted, command) in [(node, "node"), (npm, "npm")] {
        if wanted {
            std::os::unix::fs::symlink(real(command), bin.join(command)).unwrap();
        }
    }
    bin
}

/// The registry file: one agent as an npm package alone, one as a Python package alone. HOME is
/// the test's folder, so npm's cache and configuration are its own.
pub(crate) fn environment(folder: &Path, path: &str, npm: &str) -> BTreeMap<String, String> {
    let agent = |id: &str, distribution: serde_json::Value| {
        json!({ "id": id, "name": id, "version": "2.12.1", "description": "An agent",
                "distribution": distribution })
    };
    let registry = json!({ "version": "1.0.0", "agents": [
        agent("example-acp", json!({ "npx": { "package": "@example/example-acp@2.12.1" } })),
        agent("python-acp", json!({ "uvx": { "package": "python-acp==2.12.1" } })),
    ] });
    let file = folder.join("registry.json");
    std::fs::write(&file, registry.to_string()).unwrap();
    [
        (
            "LOCALIXD_REGISTRY_URL",
            format!("file://{}", file.display()),
        ),
        ("LOCALIXD_NPM_REGISTRY", npm.to_owned()),
        ("PATH", path.to_owned()),
        ("HOME", folder.to_string_lossy().into_owned()),
        // The person's own npm setting, passed through: a refused tarball is not fetched again.
        ("npm_config_fetch_retries", "0".to_owned()),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .collect()
}

/// Standard base64, padded.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let held = chunk
            .iter()
            .fold(0u32, |held, byte| (held << 8) | u32::from(*byte))
            << (8 * (3 - chunk.len()));
        for at in 0..4 {
            let shown = at <= chunk.len();
            let index = (held >> (18 - 6 * at)) & 63;
            out.push(if shown {
                char::from(ALPHABET[index as usize])
            } else {
                '='
            });
        }
    }
    out
}

fn integrity(pinned: &[u8]) -> String {
    format!("sha512-{}", base64(&Sha512::digest(pinned)))
}

/// A dependency's tarball and the bytes its registry's integrity is of.
pub(crate) struct Sdk<'a> {
    pub(crate) tarball: &'a [u8],
    pub(crate) pinned: &'a [u8],
}

/// Routes of an npm registry serving `@example/example-acp@2.12.1` at `base`, its document's
/// integrity that of `pinned`; with `sdk`, it depends on `example-sdk@1.0.0`, served too.
pub(crate) fn npm_routes(
    base: &str,
    tarball: &[u8],
    pinned: &[u8],
    sdk: Option<&Sdk<'_>>,
) -> BTreeMap<String, Vec<u8>> {
    let at = "/@example/example-acp/-/example-acp-2.12.1.tgz";
    let mut document = json!({
        "name": "@example/example-acp", "version": "2.12.1",
        "bin": { "example-acp": "dist/index.js" },
        "dist": { "tarball": format!("{base}{at}"), "integrity": integrity(pinned) },
    });
    let mut routes: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    routes.insert(at.to_owned(), tarball.to_vec());
    if let Some(sdk) = sdk {
        document["dependencies"] = json!({ "example-sdk": "1.0.0" });
        let sdk_at = "/example-sdk/-/example-sdk-1.0.0.tgz";
        let version = json!({ "name": "example-sdk", "version": "1.0.0",
            "dist": { "tarball": format!("{base}{sdk_at}"), "integrity": integrity(sdk.pinned) } });
        let packument = json!({ "name": "example-sdk", "dist-tags": { "latest": "1.0.0" },
            "versions": { "1.0.0": version } });
        routes.insert(
            "/example-sdk".to_owned(),
            packument.to_string().into_bytes(),
        );
        routes.insert(sdk_at.to_owned(), sdk.tarball.to_vec());
    }
    routes.insert(
        "/@example%2fexample-acp/2.12.1".to_owned(),
        document.to_string().into_bytes(),
    );
    routes
}

/// The agent's `package.json`, without and with its dependency.
const MANIFEST: &str = r#"{"name":"@example/example-acp","version":"2.12.1"}"#;
const MANIFEST_SDK: &str =
    r#"{"name":"@example/example-acp","version":"2.12.1","dependencies":{"example-sdk":"1.0.0"}}"#;

/// The agent's tarball; its `package.json` names the dependency when `sdk` is true.
pub(crate) fn package(sdk: bool) -> Vec<u8> {
    let manifest = if sdk { MANIFEST_SDK } else { MANIFEST };
    tar_gz(&[
        Member::Dir("package/"),
        Member::File("package/package.json".to_owned(), manifest, 0o644),
        Member::File("package/dist/index.js".to_owned(), SCRIPT, 0o644),
    ])
}

/// The dependency's tarball.
pub(crate) fn sdk_package() -> Vec<u8> {
    tar_gz(&[
        Member::Dir("package/"),
        Member::File(
            "package/package.json".to_owned(),
            r#"{"name":"example-sdk","version":"1.0.0"}"#,
            0o644,
        ),
        Member::File("package/said.txt".to_owned(), "sdk-here\n", 0o644),
    ])
}

async fn harness(home: &Path, env: &BTreeMap<String, String>, id: &str) -> Option<ResolvedHarness> {
    let found = harnesses(home, env).await.unwrap().resolved;
    found
        .into_iter()
        .find(|harness| harness.info.id.as_str() == id)
}

/// The harness's argv run as the daemon starts it: literal, with its whole environment.
fn started(harness: &ResolvedHarness) -> String {
    let args: Vec<&str> = harness.argv.args().iter().map(Arg::as_str).collect();
    let ran = std::process::Command::new(args[0])
        .args(&args[1..])
        .env_clear()
        .envs(&harness.env)
        .output()
        .unwrap();
    String::from_utf8_lossy(&ran.stdout).into_owned()
}

pub(crate) fn scratch() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    std::fs::create_dir(&home).unwrap();
    (folder, home)
}

#[tokio::test(flavor = "multi_thread")]
async fn harness_add_installs_an_npm_package_checked_runs_it_with_node_and_extends_it() {
    let (folder, home) = scratch();
    let bin = commands(folder.path(), true, false);
    let tarball = package(false);
    let server = serve_with(|base| npm_routes(base, &tarball, &tarball, None)).await;
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = environment(folder.path(), &path, &server.base);
    assert!(
        harness(&home, &env, "example-acp").await.is_none(),
        "unknown until added"
    );
    let said = add(
        &home,
        "example-acp",
        false,
        &env,
        Limits::default(),
        &localixd::progress::Progress::none(),
    )
    .await
    .map(|added| added.report)
    .unwrap();
    let script = home.join("agents/example-acp/2.12.1/package/dist/index.js");
    let script = script.to_string_lossy().into_owned();
    assert!(
        said.starts_with(&format!("{ADDED}\n  argv: [\"node\",\"{script}\"]\n")),
        "{said}"
    );
    let added = harness(&home, &env, "example-acp").await.unwrap();
    assert_eq!(added.state, HarnessState::Ready);
    assert_eq!(json!(added.argv), json!(["node", script]));
    assert_eq!(started(&added), "agent-started - no-sdk\n");

    // What a preset used to carry is the person's own entry: here the program it drives, bound.
    let toml = "[[harness]]\nid = \"example-acp\"\nextends = \"example-acp\"\nbind = { EXAMPLE_CLI = \"example\" }\n";
    std::fs::write(home.join("harnesses.toml"), toml).unwrap();
    let extended = harness(&home, &env, "example-acp").await.unwrap();
    let cli = bin.join("example").to_string_lossy().into_owned();
    assert_eq!(started(&extended), format!("agent-started {cli} no-sdk\n"));
    std::fs::remove_file(home.join("harnesses.toml")).unwrap();

    assert_eq!(
        remove(&home, "example-acp").unwrap(),
        "removed example-acp\n"
    );
    assert!(!home.join("agents/example-acp").exists());
    assert!(harness(&home, &env, "example-acp").await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn harness_add_installs_its_dependencies_with_npm_keeps_the_lockfile_and_it_starts() {
    let (folder, home) = scratch();
    let bin = commands(folder.path(), true, true);
    let (tarball, sdk) = (package(true), sdk_package());
    let pinned = Sdk {
        tarball: &sdk,
        pinned: &sdk,
    };
    let server = serve_with(|base| npm_routes(base, &tarball, &tarball, Some(&pinned))).await;
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = environment(folder.path(), &path, &server.base);
    let said = add(
        &home,
        "example-acp",
        false,
        &env,
        Limits::default(),
        &localixd::progress::Progress::none(),
    )
    .await
    .map(|added| added.report)
    .unwrap();
    assert!(said.starts_with(ADDED), "{said}");
    let package = home.join("agents/example-acp/2.12.1/package");
    let lock = std::fs::read_to_string(package.join("package-lock.json")).unwrap();
    assert!(
        lock.contains("example-sdk") && lock.contains(&integrity(&sdk)),
        "{lock}"
    );
    let added = harness(&home, &env, "example-acp").await.unwrap();
    assert_eq!(started(&added), "agent-started - sdk-here\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dependency_whose_integrity_differs_is_refused_and_leaves_nothing() {
    let (folder, home) = scratch();
    let bin = commands(folder.path(), true, true);
    let (tarball, sdk) = (package(true), sdk_package());
    let wrong = Sdk {
        tarball: &sdk,
        pinned: b"other bytes",
    };
    let server = serve_with(|base| npm_routes(base, &tarball, &tarball, Some(&wrong))).await;
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = environment(folder.path(), &path, &server.base);
    let refused = add(
        &home,
        "example-acp",
        false,
        &env,
        Limits::default(),
        &localixd::progress::Progress::none(),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.starts_with("npm could not install its dependencies: "),
        "{refused}"
    );
    assert!(!home.join("harnesses.installed.json").exists());
    assert!(!home.join("agents/example-acp").exists());
}
