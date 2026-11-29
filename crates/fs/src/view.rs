//! How harness detection looks at the machine: list a folder, follow links, read a file's size
//! and its first bytes. Nothing else, and never a process, so finding what is installed cannot
//! run it. Each call
//! answers "unreadable" (`None`, or no entries) for any failure, as detection treats a path it
//! cannot read as not there; each runs under [`crate::bounded`], so a path that never answers
//! holds only the detection waiting on it.

use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// One entry of a folder: a symbolic link, a regular file, or neither.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewEntry {
    /// Its name.
    pub name: String,
    /// It is a symbolic link (not followed).
    pub link: bool,
    /// It is a regular file (not through a link).
    pub file: bool,
}

/// What is at a path, links followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewStat {
    /// It is a regular file.
    pub file: bool,
    /// Its size in bytes.
    pub size: u64,
    /// Someone may run it (any execute bit).
    pub executable: bool,
}

/// A folder's entries; none when it cannot be read.
#[must_use]
pub fn list(dir: &Path) -> Vec<ViewEntry> {
    let Ok(names) = fs::read_dir(dir) else {
        return Vec::new();
    };
    names
        .filter_map(Result::ok)
        .map(|entry| {
            let kind = entry.file_type().ok();
            ViewEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                link: kind.is_some_and(|kind| kind.is_symlink()),
                file: kind.is_some_and(|kind| kind.is_file()),
            }
        })
        .collect()
}

/// Where a path really leads, every link followed; `None` when it leads nowhere.
#[must_use]
pub fn real(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path).ok()
}

/// What is at a path, links followed; `None` when nothing is.
#[must_use]
pub fn stat(path: &Path) -> Option<ViewStat> {
    let meta = fs::metadata(path).ok()?;
    Some(ViewStat {
        file: meta.is_file(),
        size: meta.len(),
        executable: meta.permissions().mode() & 0o111 != 0,
    })
}

/// At most `limit` bytes from the start of a file, as UTF-8 (a byte that is not replaced);
/// `None` when it cannot be read.
#[must_use]
pub fn head(path: &Path, limit: usize) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut bytes = Vec::with_capacity(limit.min(64 * 1024));
    file.take(u64::try_from(limit).unwrap_or(u64::MAX))
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}
