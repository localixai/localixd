//! The dependencies of an npm package installed beside it by the person's own `npm`, in the work
//! folder before the build is put in place, so a refusal leaves nothing. npm reads each
//! dependency's tarball from the registry the package came from and checks it against the
//! integrity that registry's metadata gives; no install script runs (`--ignore-scripts`), no
//! development dependency is taken, and the `package-lock.json` npm writes stays beside the
//! package as the record of what was installed. The tree it leaves is held to the same checks as
//! an unpacked archive: nothing outside it, no hard link, no more than the limit.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use localixd_fs::builds;
use localixd_process::{Ended, Exit, Program, Run};
use localixd_registry::npm::NpmDependencies;

use super::{InstallError, Limits};

/// How long one `npm install` may take: a large tree over a slow link.
const NPM_DEADLINE: Duration = Duration::from_secs(600);
/// The most of npm's output kept: it says what it did, and its last lines on a failure.
const NPM_OUTPUT_BYTES: usize = 1024 * 1024;
/// What npm is given of the daemon's environment: where commands are, the home its cache and
/// configuration are under, and the proxies; the person's own `npm_config_*` settings too.
pub(crate) const PASSED: [&str; 8] = [
    "PATH",
    "HOME",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
];

/// Runs `npm install` for `dependencies` in their folder under `out`, then checks the tree.
///
/// # Errors
/// [`InstallError::Npm`] when npm cannot start, fails (an integrity that differs, a dependency
/// not found) or passes its deadline; [`InstallError::Unpacked`] when the tree leaves its folder
/// or grows past the limit.
pub(super) async fn install_dependencies(
    dependencies: &NpmDependencies,
    out: &Path,
    limits: Limits,
    env: &BTreeMap<String, String>,
) -> Result<(), InstallError> {
    let registry = format!("--registry={}/", dependencies.registry);
    let args = [
        "install",
        "--ignore-scripts",
        "--omit=dev",
        "--no-audit",
        "--no-fund",
        "--no-update-notifier",
        "--package-lock=true",
        registry.as_str(),
    ];
    let passed = env.iter().filter_map(|(name, value)| {
        (PASSED.contains(&name.as_str()) || name.starts_with("npm_config_"))
            .then_some((name.as_str(), value.as_str()))
    });
    let program = Program::new("npm")
        .args(args)
        .env(passed)
        .cwd(out.join(dependencies.folder));
    let run = Run::new(program)
        .limit(NPM_OUTPUT_BYTES)
        .errors(4096)
        .deadline(NPM_DEADLINE);
    let output = localixd_process::run(&run)
        .await
        .map_err(|error| InstallError::Npm(error.to_string()))?;
    match output.ended {
        Ended::Exit(Exit::Code(0)) => {}
        Ended::Exit(_) | Ended::TimedOut => {
            let said = String::from_utf8_lossy(&output.stderr);
            let lines: Vec<&str> = said.trim().lines().collect();
            let last = lines
                .get(lines.len().saturating_sub(3)..)
                .unwrap_or_default()
                .join("; ");
            return Err(InstallError::Npm(if last.is_empty() {
                format!("exit {:?}", output.ended)
            } else {
                last
            }));
        }
    }
    let root = out.to_owned();
    tokio::task::spawn_blocking(move || builds::contained_in(&root, limits.bytes))
        .await
        .map_err(|stopped| InstallError::Npm(stopped.to_string()))??;
    Ok(())
}
