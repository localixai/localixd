//! A root's entries changed (`files/mkdir`, `/rename`, `/delete`).
//! Every path is absolute and already kept inside its root by the caller (`localixd-files`'s
//! `resolve_inside` on the entry's folder, S2); the entry itself is never followed, so a link is
//! moved or deleted as a link and what it points to is never touched. Each refusal names the
//! path it is about: the entry, or the folder it is in.
//!
//! Blocking calls: each runs under [`crate::bounded`].

use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use crate::Error;

/// The folder `path` is in (itself for the file system's root).
fn parent(path: &Path) -> PathBuf {
    path.parent().unwrap_or(path).to_path_buf()
}

/// `path`'s `lstat`, never followed: what a move checks before it resolves where the entry goes,
/// so a missing entry is refused before anything about its target.
///
/// # Errors
/// [`Error::Missing`] of `path` when nothing is there; [`Error::NotAFolder`] of the folder it is
/// in when a file stands where a folder above should be; [`Error::Io`].
pub fn entry(path: &Path) -> Result<Metadata, Error> {
    fs::symlink_metadata(path).map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotADirectory {
            Error::NotAFolder { path: parent(path) }
        } else {
            Error::io("stat", path)(source)
        }
    })
}

/// Makes the folder `path` and the folders above it.
///
/// # Errors
/// [`Error::Exists`] when anything is at `path` already (a link too); [`Error::NotAFolder`] of
/// the folder it is in when a file stands on the way; [`Error::Io`].
pub fn make_folder(path: &Path) -> Result<(), Error> {
    if fs::symlink_metadata(path).is_ok() {
        return Err(Error::Exists {
            path: path.to_path_buf(),
        });
    }
    fs::create_dir_all(path).map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotADirectory {
            Error::NotAFolder { path: parent(path) }
        } else {
            Error::Io {
                op: "make",
                path: path.to_path_buf(),
                source,
            }
        }
    })
}

/// Moves the entry at `source` to `target`, where nothing is yet; its new folder must exist and
/// be a folder. On a file system that ignores case, `a` moved to `A` finds itself there: no clash.
///
/// # Errors
/// [`Error::Missing`] of `source`, or of `target`'s folder; [`Error::IntoItself`] when `target`
/// is under `source`; [`Error::Exists`] of `target`; [`Error::NotAFolder`] of `target`'s folder
/// when it is not one; [`Error::Io`].
pub fn move_entry(source: &Path, target: &Path) -> Result<(), Error> {
    let moved = entry(source)?;
    // A folder moved into itself would leave the tree it names.
    if target != source && target.starts_with(source) {
        return Err(Error::IntoItself {
            path: target.to_path_buf(),
        });
    }
    if let Ok(there) = fs::symlink_metadata(target) {
        let itself = there.ino() == moved.ino() && there.dev() == moved.dev();
        if !itself {
            return Err(Error::Exists {
                path: target.to_path_buf(),
            });
        }
    }
    let folder = parent(target);
    if !entry(&folder)?.is_dir() {
        return Err(Error::NotAFolder { path: folder });
    }
    fs::rename(source, target).map_err(|source_error| Error::Io {
        op: "move",
        path: source.to_path_buf(),
        source: source_error,
    })
}

/// Deletes the entry at `path` for good: a file or a link (never what it points to) unlinked, a
/// folder removed when empty, or with all it holds when `recursive` (links inside it removed as
/// links, never followed).
///
/// # Errors
/// [`Error::Missing`]; [`Error::NotEmpty`] for a folder with something in it and no
/// `recursive`; [`Error::NotAFolder`] of the folder it is in; [`Error::Io`].
pub fn remove_entry(path: &Path, recursive: bool) -> Result<(), Error> {
    let found = entry(path)?;
    let failed = |source| Error::Io {
        op: "delete",
        path: path.to_path_buf(),
        source,
    };
    if !found.is_dir() {
        return fs::remove_file(path).map_err(failed);
    }
    if recursive {
        // `remove_dir_all` removes a link as a link and never follows one.
        return fs::remove_dir_all(path).map_err(failed);
    }
    let mut inside = fs::read_dir(path).map_err(Error::io("list", path))?;
    if inside.next().is_some() {
        return Err(Error::NotEmpty {
            path: path.to_path_buf(),
        });
    }
    fs::remove_dir(path).map_err(failed)
}
