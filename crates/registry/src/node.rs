//! Node.js for the adapters the daemon installs with npm (`adapters`), when the person has none:
//! the newest long-term-support release of the official distribution, its build for this
//! machine, and the SHA-256 the release's `SHASUMS256.txt` gives it. Fetching, checking and
//! unpacking are the shell's (`crates/localixd/src/node.rs`), as for a registry build.

use serde_json::Value;

use crate::entry::{Platform, Sha256};

/// Where the official releases are; `LOCALIXD_NODE_DIST` points the daemon elsewhere.
pub const NODE_DIST_URL: &str = "https://nodejs.org/dist";

/// The release list is refused above 4 MiB (it is a few hundred KiB).
pub const INDEX_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// A release's sums are refused above 64 KiB (they are a few KiB).
pub const SUMS_MAX_BYTES: u64 = 64 * 1024;

/// A build of Node.js to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeBuild {
    /// The release, `v24.11.1`.
    pub version: String,
    /// The archive's address.
    pub archive: String,
    /// The folder the archive unpacks to, `node-v24.11.1-darwin-arm64`.
    pub folder: String,
    /// Its SHA-256.
    pub sha256: Sha256,
}

/// How the official distribution names `platform`'s build; none where it has none (musl,
/// Windows: the daemon does not run there).
#[must_use]
pub const fn system(platform: Platform) -> Option<&'static str> {
    match platform {
        Platform::DarwinAarch64 => Some("darwin-arm64"),
        Platform::DarwinX86_64 => Some("darwin-x64"),
        Platform::LinuxAarch64 => Some("linux-arm64"),
        Platform::LinuxX86_64 => Some("linux-x64"),
        Platform::LinuxAarch64Musl
        | Platform::LinuxX86_64Musl
        | Platform::WindowsAarch64
        | Platform::WindowsX86_64 => None,
    }
}

/// The newest long-term-support release `index.json` lists (it lists the newest first).
#[must_use]
pub fn newest_lts(index: &Value) -> Option<String> {
    index.as_array()?.iter().find_map(|release| {
        let lts = release.get("lts")?;
        let supported = lts.as_str().is_some_and(|name| !name.is_empty());
        let version = release.get("version")?.as_str()?;
        (supported && is_release(version)).then(|| version.to_owned())
    })
}

/// Whether `text` is `v<major>.<minor>.<patch>`.
fn is_release(text: &str) -> bool {
    let Some(numbers) = text.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<&str> = numbers.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The build of `version` for `system` that the release's `sums` list, at `dist`.
#[must_use]
pub fn build(dist: &str, version: &str, system: &str, sums: &str) -> Option<NodeBuild> {
    if !is_release(version) {
        return None;
    }
    let folder = format!("node-{version}-{system}");
    let file = format!("{folder}.tar.gz");
    let sha256 = sums.lines().find_map(|line| {
        let (digest, name) = line.split_once(char::is_whitespace)?;
        (name.trim_start() == file).then(|| Sha256::parse(digest))?
    })?;
    Some(NodeBuild {
        version: version.to_owned(),
        archive: format!("{}/{version}/{file}", dist.trim_end_matches('/')),
        folder,
        sha256,
    })
}

/// Where a release's sums are.
#[must_use]
pub fn sums_url(dist: &str, version: &str) -> String {
    format!("{}/{version}/SHASUMS256.txt", dist.trim_end_matches('/'))
}

/// Where the release list is.
#[must_use]
pub fn index_url(dist: &str) -> String {
    format!("{}/index.json", dist.trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{build, newest_lts, system};
    use crate::entry::Platform;

    #[test]
    fn takes_the_newest_long_term_release() {
        let index = json!([
            { "version": "v27.1.0", "lts": false },
            { "version": "v26.3.0", "lts": "Lithium" },
            { "version": "v24.9.0", "lts": "Krypton" },
        ]);
        assert_eq!(newest_lts(&index).as_deref(), Some("v26.3.0"));
        assert_eq!(
            newest_lts(&json!([{ "version": "v27.1.0", "lts": false }])),
            None
        );
        assert_eq!(newest_lts(&json!([{ "version": "x", "lts": "A" }])), None);
        assert_eq!(newest_lts(&json!({})), None);
    }

    #[test]
    fn finds_this_machines_build_and_its_digest() {
        let digest = "a".repeat(64);
        let sums = format!(
            "{}  node-v26.3.0-darwin-x64.tar.gz\n{digest}  node-v26.3.0-darwin-arm64.tar.gz\n",
            "b".repeat(64)
        );
        let found = build("https://n.example/dist/", "v26.3.0", "darwin-arm64", &sums).unwrap();
        assert_eq!(
            found.archive,
            "https://n.example/dist/v26.3.0/node-v26.3.0-darwin-arm64.tar.gz"
        );
        assert_eq!(found.folder, "node-v26.3.0-darwin-arm64");
        assert_eq!(found.sha256.as_hex(), digest);
        assert_eq!(build("https://n", "v26.3.0", "linux-x64", &sums), None);
        assert_eq!(build("https://n", "26.3.0", "darwin-arm64", &sums), None);
    }

    #[test]
    fn names_a_build_only_where_the_distribution_has_one() {
        assert_eq!(system(Platform::DarwinAarch64), Some("darwin-arm64"));
        assert_eq!(system(Platform::LinuxX86_64), Some("linux-x64"));
        assert_eq!(system(Platform::LinuxX86_64Musl), None);
    }
}
