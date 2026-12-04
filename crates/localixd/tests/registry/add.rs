//! `localixd harness add | remove` and `available` over a registry file of the person's own
//! (`LOCALIXD_REGISTRY_URL=file://…`), as the Bun daemon's `harness-registry.ts` says them.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use localixd::added::{add, available, remove};
use localixd::install::Limits;
use serde_json::json;

use super::npm::{commands, npm_routes, package};
use super::server::serve_with;

/// The registry file with one agent, an npm package an npm registry on this machine serves, and
/// a fake `node` on PATH.
pub(crate) async fn registry(folder: &Path, icon: &str) -> BTreeMap<String, String> {
    let entry = json!({
        "id": "example-agent", "name": "Example Agent", "version": "2.12.1", "description": "An agent for the tests",
        "icon": icon,
        "distribution": { "npx": { "package": "@example/example-acp@2.12.1", "args": ["--acp"], "env": { "EXAMPLE_MODE": "acp" } } },
    });
    let tarball = package(false);
    let server = serve_with(|base| npm_routes(base, &tarball, &tarball, None)).await;
    let bin = commands(folder, true, false);
    let path = folder.join("registry.json");
    std::fs::write(
        &path,
        json!({ "version": "1.0.0", "agents": [entry, { "id": "broken" }] }).to_string(),
    )
    .unwrap();
    [
        (
            "LOCALIXD_REGISTRY_URL".to_owned(),
            format!("file://{}", path.display()),
        ),
        ("LOCALIXD_NPM_REGISTRY".to_owned(), server.base),
        (
            "PATH".to_owned(),
            format!("{}:/usr/bin:/bin", bin.display()),
        ),
    ]
    .into()
}

/// `add` with the default limits, watched by nobody.
async fn adding(
    home: &Path,
    id: &str,
    force: bool,
    env: &BTreeMap<String, String>,
) -> Result<String, localixd::added::AddError> {
    add(
        home,
        id,
        force,
        env,
        Limits::default(),
        &localixd::progress::Progress::none(),
    )
    .await
    .map(|added| added.report)
}

async fn refused(home: &Path, id: &str, force: bool, env: &BTreeMap<String, String>) -> String {
    adding(home, id, force, env).await.unwrap_err().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn adds_an_npm_agent_as_data_says_what_it_did_and_takes_it_away() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let env = registry(folder.path(), "http://i.example/a.svg").await;
    let said = adding(&home, "example-agent", false, &env).await.unwrap();
    let script = home.join("agents/example-agent/2.12.1/package/dist/index.js");
    let script = script.to_string_lossy().into_owned();
    assert!(said.starts_with(&format!(
        "added example-agent 2.12.1 (npm package, SHA-512 checked, run with node)\n  argv: [\"node\",\"{script}\",\"--acp\"]\n  env from the registry: EXAMPLE_MODE\n"
    )), "{said}");
    assert!(
        said.contains("  note: its icon is not on https, so not kept\n"),
        "{said}"
    );
    assert!(
        said.ends_with("Then: localixd harness check example-agent\n"),
        "{said}"
    );
    let installed: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(home.join("harnesses.installed.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(installed[0]["argv"], json!(["node", script, "--acp"]));
    assert_eq!(installed[0]["requires"][0]["command"], json!("node"));
    let mode = |name: &str| {
        std::fs::metadata(home.join(name))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(
        (
            mode("harnesses.installed.json"),
            mode("registry.cache.json")
        ),
        (0o600, 0o600)
    );
    let listed = available(&home, &env).await.unwrap();
    // The built-in entries the registry does not list follow its own.
    let mut extra = String::new();
    for entry in localixd_registry::extra::built_in() {
        let (id, name, version) = (entry.id, entry.name, entry.version);
        let version = version.as_str();
        writeln!(
            extra,
            "{id:24} {name:24} {version:12} build, SHA-256 checked"
        )
        .unwrap();
    }
    assert_eq!(
        listed,
        format!(
            "{:24} {:24} {:12} npm package, SHA-512 checked, run with node (added)\n{extra}",
            "example-agent", "Example Agent", "2.12.1"
        )
    );

    let again = refused(&home, "example-agent", false, &env).await;
    assert_eq!(
        again,
        "example-agent is already added; --force installs it again"
    );
    assert!(adding(&home, "example-agent", true, &env).await.is_ok());

    assert_eq!(
        remove(&home, "example-agent").unwrap(),
        "removed example-agent\n"
    );
    assert_eq!(
        std::fs::read_to_string(home.join("harnesses.installed.json"))
            .unwrap()
            .trim(),
        "[]"
    );
    let twice = remove(&home, "example-agent").unwrap_err().to_string();
    assert_eq!(
        twice,
        "example-agent was not added; localixd harnesses lists what there is"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_an_id_that_is_not_one_and_one_the_registry_does_not_list() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let env = registry(folder.path(), "https://i.example/a.svg").await;
    assert_eq!(
        refused(&home, "Bad_Id", false, &env).await,
        "Bad_Id is not an agent id (lowercase letters, digits, dashes)"
    );
    assert_eq!(
        refused(&home, "nobody", false, &env).await,
        "the registry lists no agent nobody; localixd harness available"
    );
    let unknown = remove(&home, "nobody").unwrap_err().to_string();
    assert_eq!(
        unknown,
        "nobody was not added; localixd harnesses lists what there is"
    );
    let mut gone = env.clone();
    gone.insert(
        "LOCALIXD_REGISTRY_URL".to_owned(),
        "file:///nonexistent/registry.json".to_owned(),
    );
    assert_eq!(
        refused(&home, "example-agent", false, &gone).await,
        "file:///nonexistent/registry.json does not exist"
    );
    let mut published = env;
    published.insert(
        "LOCALIXD_REGISTRY_URL".to_owned(),
        "http://example.com/registry.json".to_owned(),
    );
    assert_eq!(
        refused(&home, "example-agent", false, &published).await,
        "http://example.com/registry.json is not an address that can be fetched (https:)"
    );
}
