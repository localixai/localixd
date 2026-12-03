//! `localixd harness add` refusing an npm package or a registry entry it may not run: a tarball
//! whose digest differs, no `node` on PATH, dependencies to install and no `npm`, and an agent
//! only on the Python index. A refusal leaves nothing.

use std::path::PathBuf;

use localixd::added::add;
use localixd::install::Limits;

use super::npm::{Sdk, commands, environment, npm_routes, package, scratch, sdk_package};
use super::server::serve_with;

#[tokio::test(flavor = "multi_thread")]
async fn harness_add_refuses_a_digest_that_differs_no_node_no_npm_or_only_pypi() {
    let (folder, home) = scratch();
    let tarball = package(true);
    let sdk = sdk_package();
    let pinned = Sdk {
        tarball: &sdk,
        pinned: &sdk,
    };
    let server = serve_with(|base| npm_routes(base, &tarball, b"other", Some(&pinned))).await;
    let refused = |id: &'static str, path: PathBuf| {
        let (home, folder) = (home.clone(), folder.path().to_owned());
        let npm = server.base.clone();
        async move {
            let env = environment(&folder, &path.to_string_lossy(), &npm);
            add(
                &home,
                id,
                false,
                &env,
                Limits::default(),
                &localixd::progress::Progress::none(),
            )
            .await
            .unwrap_err()
            .to_string()
        }
    };
    let with = commands(&folder.path().join("with"), true, true);
    let differs = refused("example-acp", with.clone()).await;
    assert!(differs.contains(": its SHA-512 is "), "{differs}");
    assert!(!home.join("harnesses.installed.json").exists());
    assert!(!home.join("agents/example-acp").exists());
    assert_eq!(
        refused("python-acp", with).await,
        "python-acp is only a Python package run by uvx, which resolves its dependencies when it \
         runs with no pinned hash; localixd runs nothing unchecked, so install it yourself and \
         add it to harnesses.toml"
    );
    let no_npm = commands(&folder.path().join("no-npm"), true, false);
    assert_eq!(
        refused("example-acp", no_npm).await,
        "example-acp needs 1 npm dependencies installed beside it, and no npm is on PATH; install \
         Node.js with npm (https://nodejs.org), then localixd harness add example-acp"
    );
    let no_node = commands(&folder.path().join("no-node"), false, false);
    assert_eq!(
        refused("example-acp", no_node).await,
        "example-acp is an npm package that runs on Node.js, and no node is on PATH; install \
         Node.js (https://nodejs.org), then localixd harness add example-acp"
    );
}
