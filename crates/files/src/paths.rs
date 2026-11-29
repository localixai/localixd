//! Paths kept inside a root (the daemon's S2): by their segments, and
//! by where they really lead once links are followed. The second needs the machine, so it is a
//! function the caller passes (`localixd-fs`'s `real_or_nearest`, run off the async threads); the
//! decision stays here.

use std::path::{Component, Path, PathBuf};

use localixd_contracts::ext::files::FilesErrorKind;

/// Why a path was not resolved inside its root.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused<E> {
    /// A refusal the client is told as `kind` (`outside`, `not-a-folder`, ...).
    #[error("refused as {0:?}")]
    Kind(FilesErrorKind),
    /// The machine could not say where the path leads.
    #[error("the path's real place could not be read")]
    Read(#[source] E),
}

/// Whether `path` is `root` or under it, compared by whole components (`/r2` is not under `/r`)
/// and with no `..` left after the root.
#[must_use]
pub fn inside(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|rest| {
        rest.components()
            .all(|part| matches!(part, Component::Normal(_)))
    })
}

/// `path` (relative, `/`-separated) joined to `root`, `""` and `.` segments dropped as Node's
/// `join` drops them.
///
/// # Errors
/// [`FilesErrorKind::Outside`] for a `..` that would climb above the root (the contract refuses
/// `..` already; this holds without it) and for a NUL, which no file name holds.
pub fn joined(root: &Path, path: &str) -> Result<PathBuf, FilesErrorKind> {
    if path.contains('\0') {
        return Err(FilesErrorKind::Outside);
    }
    let mut out = root.to_path_buf();
    let mut depth = 0_usize;
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                depth = depth.checked_sub(1).ok_or(FilesErrorKind::Outside)?;
                out.pop();
            }
            name => {
                out.push(name);
                depth = depth.saturating_add(1);
            }
        }
    }
    Ok(out)
}

/// The absolute path of `path` inside `root` (a real path), as `resolveInside` decides it: by its
/// segments, then by where `real_of` says the joined path (or its nearest existing ancestor, the
/// folder a new file would go in) really leads, so a link pointing out of the root is refused for
/// a path that exists and for one under it that does not yet.
///
/// # Errors
/// [`Refused::Kind`] with `outside` when the path leaves the root either way;
/// [`Refused::Read`] with what `real_of` failed with.
pub fn resolve_inside<E>(
    root: &Path,
    path: &str,
    real_of: impl FnOnce(&Path) -> Result<PathBuf, E>,
) -> Result<PathBuf, Refused<E>> {
    let joined = joined(root, path).map_err(Refused::Kind)?;
    let real = real_of(&joined).map_err(Refused::Read)?;
    if inside(&real, root) {
        Ok(joined)
    } else {
        Err(Refused::Kind(FilesErrorKind::Outside))
    }
}

/// `a/b` for the folder of a path relative to the root; `""` for the root itself.
#[must_use]
pub fn folder_of(relative: &str) -> &str {
    relative.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// A path under `root` as the watch says it: relative, `/` between its segments, `""` for the
/// root itself; `None` when it is not under the root or not UTF-8 (what changed is then not
/// known by name).
#[must_use]
pub fn relative(root: &Path, path: &Path) -> Option<String> {
    let rest = path.strip_prefix(root).ok()?;
    let mut out = String::with_capacity(rest.as_os_str().len());
    for part in rest.components() {
        let Component::Normal(name) = part else {
            return None;
        };
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(name.to_str()?);
    }
    Some(out)
}
