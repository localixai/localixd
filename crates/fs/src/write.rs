//! A file written whole and atomically (`files/write`):
//! checked against the version it replaces, then written beside it under a temporary name
//! (`.<name>.<12 hex>.tmp`) and renamed over it, so a reader or a watch never sees half of it.
//! The mode of the file it replaces is kept (0644 for a new one), set on the open file so the
//! umask does not change it; the temporary is removed on any failure; the folders above are made.
//!
//! Blocking: run it under [`crate::bounded`]. That a check and its rename never interleave with
//! another write of the same file is the core's (one write of a file at a time).

use std::fs::{self, File, OpenOptions, Permissions};
use std::hash::{BuildHasher, RandomState};
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::Error;
use crate::tree;

/// The mode a new file is given.
const NEW_MODE: u32 = 0o644;

/// How many temporary names are tried before the write gives up (each is 48 random bits, so a
/// second is already a collision with a file someone made by that name).
const TRIES: u32 = 4;

/// What a write left: the new version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// SHA-256 of the bytes written, hex.
    pub hash: String,
    /// How many bytes.
    pub size: u64,
}

/// Writes `bytes` to `path` whole, atomically, if the file there is the version `base` names
/// (its SHA-256, hex; `None`: no file may be there).
///
/// # Errors
/// [`Error::Conflict`] when it is not that version; [`Error::NotAFile`] when something other than
/// a file is there; [`Error::NotAFolder`] when a file stands where a folder above should be;
/// [`Error::Io`] when the machine refuses (the temporary is gone then).
pub fn replace(path: &Path, bytes: &[u8], base: Option<&str>) -> Result<Written, Error> {
    let now = match tree::read(path, 0, 0) {
        Ok(content) => Some(content.hash),
        Err(Error::Missing { .. }) => None,
        Err(error) => return Err(error),
    };
    if now.as_deref() != base {
        return Err(Error::Conflict {
            path: path.to_path_buf(),
        });
    }
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(Error::NotAFile {
            path: path.to_path_buf(),
        });
    };
    fs::create_dir_all(folder).map_err(Error::io("make", folder))?;
    // `stat`, links followed: the mode kept is that of the file a link points to.
    let mode = fs::metadata(path).map_or(NEW_MODE, |meta| meta.permissions().mode() & 0o777);
    let name = name.to_string_lossy();
    beside(folder, &name, bytes, mode, |temporary| {
        fs::rename(temporary, path)
    })
    .map_err(Error::io("write", path))?;
    Ok(Written {
        hash: crate::hex(&Sha256::digest(bytes)),
        size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
    })
}

/// A temporary file, removed when dropped unless it was moved into place (test-fixture-raii's
/// guard, here in working code: every way out of [`beside`] removes it).
struct Temporary {
    path: PathBuf,
    placed: bool,
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.placed {
            // Nothing to do when it is gone already; a failure here leaves a hidden `.tmp`
            // the next write does not trip on (a fresh name each time).
            let _gone = fs::remove_file(&self.path);
        }
    }
}

/// A fresh temporary name beside `name` in `folder`.
fn temporary_name(folder: &Path, name: &str) -> PathBuf {
    // 48 bits from the standard library's per-process random keys: no dependency for a name
    // that `create_new` makes sure is unused anyway.
    let random = RandomState::new().hash_one(name) & 0xffff_ffff_ffff;
    let mut hex = crate::hex(&random.to_be_bytes());
    hex.drain(..4);
    folder.join(format!(".{name}.{hex}.tmp"))
}

/// `bytes` written to a new temporary beside `name` in `folder` with `mode`, then `place`d (the
/// rename over the file); the temporary is removed when anything fails.
fn beside(
    folder: &Path,
    name: &str,
    bytes: &[u8],
    mode: u32,
    place: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let (mut file, mut temporary) = create(folder, name, mode)?;
    file.write_all(bytes)?;
    file.set_permissions(Permissions::from_mode(mode))?;
    drop(file);
    place(&temporary.path)?;
    temporary.placed = true;
    Ok(())
}

/// A new temporary file, open for writing, its guard beside it.
fn create(folder: &Path, name: &str, mode: u32) -> std::io::Result<(File, Temporary)> {
    let mut last = None;
    for _ in 0..TRIES {
        let path = temporary_name(folder, name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&path)
        {
            Ok(file) => {
                let temporary = Temporary {
                    path,
                    placed: false,
                };
                return Ok((file, temporary));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => last = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no temporary name was free")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test code: a failure is the test's")]

    use super::*;

    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_new_file_is_0644_its_folders_made_a_replaced_one_keeps_its_mode() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("docs/a.sh");
        let made = replace(&path, b"one", None).unwrap();
        assert_eq!(mode_of(&path), 0o644);
        assert_eq!(made.size, 3);
        fs::set_permissions(&path, Permissions::from_mode(0o750)).unwrap();
        let next = replace(&path, b"two!", Some(&made.hash)).unwrap();
        assert_eq!(mode_of(&path), 0o750);
        assert_eq!(fs::read(&path).unwrap(), b"two!");
        assert_eq!(tree::read(&path, 64, 64).unwrap().hash, next.hash);
        assert_eq!(names(&dir.path().join("docs")), ["a.sh"]);
    }

    #[test]
    fn a_stale_or_missing_base_is_a_conflict_and_nothing_is_written() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.txt");
        let made = replace(&path, b"base", None).unwrap();
        for base in [None, Some("stale")] {
            let refused = replace(&path, b"other", base).unwrap_err();
            assert!(matches!(refused, Error::Conflict { .. }), "{refused}");
        }
        let gone = dir.path().join("gone.txt");
        let refused = replace(&gone, b"x", Some(&made.hash)).unwrap_err();
        assert!(matches!(refused, Error::Conflict { .. }), "{refused}");
        assert_eq!(fs::read(&path).unwrap(), b"base");
        assert_eq!(names(dir.path()), ["a.txt"]);
    }

    #[test]
    fn no_temporary_is_left_after_a_failure() {
        let dir = tempfile::TempDir::new().unwrap();
        let failed = beside(dir.path(), "a.txt", b"half", 0o644, |temporary| {
            assert!(temporary.exists());
            Err(std::io::Error::other("the rename failed"))
        });
        assert!(failed.is_err());
        assert_eq!(names(dir.path()), Vec::<String>::new());
        // And a temporary that cannot be made leaves nothing either.
        fs::set_permissions(dir.path(), Permissions::from_mode(0o500)).unwrap();
        let refused = replace(&dir.path().join("b.txt"), b"x", None).unwrap_err();
        fs::set_permissions(dir.path(), Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(refused, Error::Io { .. }), "{refused}");
        assert_eq!(names(dir.path()), Vec::<String>::new());
    }
}
