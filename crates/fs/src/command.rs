//! Where a command is: a name with a `/` is that path, made
//! absolute against the daemon's folder; a bare name is the first executable file of that name in
//! the folders of `PATH`, in order. Symbolic links are followed, as a shell follows them.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

/// The absolute path `command` runs from, given the daemon's `PATH` and its working folder;
/// none when it is nowhere to be run.
#[must_use]
pub fn find_command(command: &str, path: Option<&str>, cwd: &Path) -> Option<PathBuf> {
    if command.is_empty() {
        return None;
    }
    if command.contains('/') {
        let candidate = cwd.join(command);
        return runnable(&candidate).then_some(candidate);
    }
    path?
        .split(':')
        .filter(|folder| !folder.is_empty())
        .map(|folder| Path::new(folder).join(command))
        .find(|candidate| candidate.is_absolute() && runnable(candidate))
}

/// Whether a path is a file someone may execute.
fn runnable(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
}
