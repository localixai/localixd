//! Node.js of the daemon's own, for the adapters it installs with npm (`crate::warm`) where the
//! person has no npm: the newest long-term-support release of the official distribution, its
//! build pinned to the SHA-256 the release's `SHASUMS256.txt` gives, installed as a registry build
//! is (`install::install_build`) into `<home>/node/<version>`, and `<home>/node/bin` linked to its
//! `bin`. The daemon's PATH ends with that folder ([`widen`]), so what npm installs there runs
//! with it, and a person's own Node.js, earlier on PATH, always wins.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use localixd_http::{Client, HttpError};
use localixd_registry::definition::BuildDigest;
use localixd_registry::entry::Target;
use localixd_registry::node::{
    INDEX_MAX_BYTES, NODE_DIST_URL, SUMS_MAX_BYTES, build, index_url, newest_lts, sums_url, system,
};

use crate::install::{Build, InstallError, Limits, install_build};
use crate::registry::this_platform;

/// How long one download of the distribution may take: 50 MiB on a slow line.
const REQUEST_DEADLINE: Duration = Duration::from_secs(300);

/// Why the daemon's own Node.js could not be had.
#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    /// The distribution could not be read.
    #[error(transparent)]
    Http(#[from] HttpError),
    /// Its list or sums do not say what is needed.
    #[error("the Node.js distribution at {0} lists no build for this machine")]
    NoBuild(String),
    /// The build could not be installed.
    #[error(transparent)]
    Install(#[from] InstallError),
    /// `<home>/node/bin` could not be linked.
    #[error("{}: {source}", .path.display())]
    Link {
        /// The link.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
}

/// The folder the daemon's Node.js is reached by: on its PATH, last.
#[must_use]
pub fn bin(home: &Path) -> PathBuf {
    home.join("node/bin")
}

/// Where npm installs an adapter globally when the person's own global folder cannot be written.
#[must_use]
pub fn prefix(home: &Path) -> PathBuf {
    home.join("npm")
}

/// `env`'s `PATH` with the daemon's own folders after it: its Node.js, and the adapters npm put
/// under [`prefix`]. Each is there before it exists, so what is installed later is found.
pub fn widen(env: &mut BTreeMap<String, String>, home: &Path) {
    let ours = [prefix(home).join("bin"), bin(home)];
    let mut folders: Vec<String> = env.get("PATH").map_or_else(Vec::new, |path| {
        path.split(':').map(str::to_owned).collect()
    });
    for folder in ours
        .iter()
        .map(|folder| folder.to_string_lossy().into_owned())
    {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    env.insert("PATH".to_owned(), folders.join(":"));
}

/// The npm to install with: the first on `env`'s `PATH` (the person's, else the daemon's own),
/// else the daemon's own, installed now.
///
/// # Errors
/// [`NodeError`] when there is none and it cannot be installed.
pub async fn npm(home: &Path, env: &BTreeMap<String, String>) -> Result<PathBuf, NodeError> {
    let path = env.get("PATH").map(String::as_str);
    if let Some(found) = localixd_fs::command::find_command("npm", path, home) {
        return Ok(found);
    }
    install(home, env).await?;
    Ok(bin(home).join("npm"))
}

/// The newest long-term-support Node.js, installed into the daemon's folder and linked.
async fn install(home: &Path, env: &BTreeMap<String, String>) -> Result<(), NodeError> {
    let dist = env
        .get("LOCALIXD_NODE_DIST")
        .map_or(NODE_DIST_URL, String::as_str);
    let client = Client::new(REQUEST_DEADLINE);
    let no_build = || NodeError::NoBuild(dist.to_owned());
    let system = this_platform().and_then(system).ok_or_else(no_build)?;
    let index = client.get(&index_url(dist), INDEX_MAX_BYTES).await?;
    let index = serde_json::from_slice(&index).map_err(|_bad| no_build())?;
    let version = newest_lts(&index).ok_or_else(no_build)?;
    let sums = client
        .get(&sums_url(dist, &version), SUMS_MAX_BYTES)
        .await?;
    let sums = String::from_utf8_lossy(&sums);
    let found = build(dist, &version, system, &sums).ok_or_else(no_build)?;
    let target = Target {
        archive: found.archive.clone(),
        sha256: Some(found.sha256.clone()),
        cmd: format!("./{}/bin/node", found.folder),
        args: None,
        env: None,
    };
    let digest = BuildDigest::Sha256(found.sha256.clone());
    let dir = home.join("node").join(&found.version);
    let build = Build {
        name: "node",
        target: &target,
        digest: &digest,
    };
    let node = install_build(build, &dir, &client, Limits::default(), env).await?;
    let target_bin = node.parent().map_or_else(|| dir.clone(), Path::to_path_buf);
    link(&bin(home), &target_bin)
}

/// `link` pointed at `to`, in place of what it was: a fresh link renamed over it.
fn link(link: &Path, to: &Path) -> Result<(), NodeError> {
    let failed = |source| NodeError::Link {
        path: link.to_owned(),
        source,
    };
    let fresh = link.with_extension("new");
    match std::fs::remove_file(&fresh) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => return Err(failed(source)),
    }
    std::os::unix::fs::symlink(to, &fresh).map_err(failed)?;
    std::fs::rename(&fresh, link).map_err(failed)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use super::widen;

    #[test]
    fn the_daemons_own_folders_come_last_and_once() {
        let home = Path::new("/h/.localixd");
        let mut env: BTreeMap<String, String> = [("PATH".to_owned(), "/a:/b".to_owned())].into();
        widen(&mut env, home);
        widen(&mut env, home);
        assert_eq!(
            env["PATH"],
            "/a:/b:/h/.localixd/npm/bin:/h/.localixd/node/bin"
        );
    }
}
