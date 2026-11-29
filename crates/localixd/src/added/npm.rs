//! An npm package of the registry made a build: its version document read from the npm registry,
//! its tarball pinned to the SHA-512 the document's integrity gives, and run with the person's
//! own `node` (`localixd_registry::npm`); dependencies it does not bundle are installed by the
//! person's own `npm` (`crate::install`). Never `npx` at run time, never a download without a
//! digest. Refused before anything is fetched when no `node` is on PATH, and before anything is
//! unpacked when it has dependencies and no `npm` is on PATH.

use std::collections::BTreeMap;
use std::path::Path;

use localixd_registry::Entry;
use localixd_registry::definition::BinaryPlan;
use localixd_registry::npm::{
    NPM_REGISTRY_URL, NpmPackage, RELEASE_MAX_BYTES, node_plan, parse_release,
};

use super::AddError;
use crate::registry::{RegistryError, Source};

fn refused(why: impl std::fmt::Display) -> AddError {
    AddError::Refused(why.to_string())
}

/// The build `package` (the npm package of `entry`) becomes under `root` (`<home>/agents`).
/// `LOCALIXD_NPM_REGISTRY` reads it from another npm registry, whose tarballs must be under it.
///
/// # Errors
/// [`AddError::Refused`] when `node` is not on PATH (or `npm`, for a package with dependencies to
/// install), or the version document is not JSON, is
/// another package's, has no SHA-512 or names no script; [`AddError::Registry`] when it cannot be
/// read.
pub(super) async fn npm_build(
    entry: &Entry,
    package: &NpmPackage,
    source: &Source,
    env: &BTreeMap<String, String>,
    root: &str,
) -> Result<BinaryPlan, AddError> {
    let path = env.get("PATH").map(String::as_str);
    if localixd_fs::command::find_command("node", path, Path::new("/")).is_none() {
        return Err(refused(format!(
            "{} is an npm package that runs on Node.js, and no node is on PATH; install Node.js \
             (https://nodejs.org), then localixd harness add {}",
            entry.id, entry.id
        )));
    }
    let npm = env
        .get("LOCALIXD_NPM_REGISTRY")
        .map_or(NPM_REGISTRY_URL, String::as_str);
    let url = package.release_url(npm);
    let bytes = source
        .client
        .get(&url, RELEASE_MAX_BYTES)
        .await
        .map_err(RegistryError::from)?;
    let document: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_bad| refused(format!("{url} is not JSON")))?;
    let release = parse_release(&document, package, npm).map_err(refused)?;
    if release.unbundled > 0
        && localixd_fs::command::find_command("npm", path, Path::new("/")).is_none()
    {
        return Err(refused(format!(
            "{} needs {} npm dependencies installed beside it, and no npm is on PATH; install \
             Node.js with npm (https://nodejs.org), then localixd harness add {}",
            entry.id, release.unbundled, entry.id
        )));
    }
    node_plan(entry, package, &release, root).map_err(refused)
}
