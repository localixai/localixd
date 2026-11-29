//! A root's files as `files/list`, `files/read` and the path guard read them: the I/O half of
//! each, a listing, a file's bytes, a path's links. Blocking calls: each runs under
//! [`crate::bounded`]. What the answers mean (the order, text or binary, inside the root or not)
//! is `localixd-files`'s.

use std::fs::{self, File, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use localixd_contracts::ext::files::{FileEntry, FileKind};
use localixd_contracts::wire::{Count, NonNegative};
use sha2::{Digest, Sha256};

use crate::Error;

/// How much is read at a time while a file is hashed.
const CHUNK_BYTES: usize = 64 * 1024;

/// The real path of `path`, every link followed, or of its nearest ancestor that exists with
/// the rest appended: where a new file under it would really go.
///
/// # Errors
/// [`Error::NotAFolder`] when a file stands where a folder of the path should be;
/// [`Error::Io`] when the machine refuses (a permission, a loop of links).
pub fn real_or_nearest(path: &Path) -> Result<PathBuf, Error> {
    match fs::canonicalize(path) {
        Ok(real) => Ok(real),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                return Ok(path.to_path_buf());
            };
            Ok(real_or_nearest(parent)?.join(name))
        }
        Err(error) => Err(Error::io("resolve", path)(error)),
    }
}

/// Milliseconds since the epoch with their fraction, as Node's `mtimeMs` (0 for a moment
/// before the epoch or one the machine cannot say). `None` cannot happen: a duration is never
/// negative; it is kept as an `Option` so no `unwrap` stands in for that reasoning.
fn modified_ms(meta: &Metadata) -> Option<NonNegative> {
    let millis = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0);
    NonNegative::try_from(millis).ok()
}

fn kind_of(meta: &Metadata) -> FileKind {
    let kind = meta.file_type();
    if kind.is_dir() {
        FileKind::Dir
    } else if kind.is_file() {
        FileKind::File
    } else if kind.is_symlink() {
        FileKind::Link
    } else {
        FileKind::Other
    }
}

/// One folder's entries, as many as `most` in the order the machine lists them, each by `lstat`
/// (a link is listed as a link, never followed, S2); an entry gone before its `lstat` is left
/// out. Also how many names the folder held, so the caller says whether the list was cut.
///
/// # Errors
/// [`Error::Missing`], [`Error::NotAFolder`], or [`Error::Io`] for the folder itself.
pub fn list(folder: &Path, most: usize) -> Result<(Vec<FileEntry>, usize), Error> {
    let names = fs::read_dir(folder).map_err(Error::io("list", folder))?;
    let mut entries = Vec::with_capacity(most.min(1024));
    let mut found = 0_usize;
    for name in names {
        let Ok(name) = name else { continue };
        found = found.saturating_add(1);
        if entries.len() == most {
            continue;
        }
        let Ok(meta) = name.metadata() else { continue };
        let Some(modified) = modified_ms(&meta) else {
            continue;
        };
        let kind = kind_of(&meta);
        let size = matches!(kind, FileKind::File)
            .then(|| Count::new(meta.len()).ok())
            .flatten();
        entries.push(FileEntry {
            name: name.file_name().to_string_lossy().into_owned(),
            kind,
            size,
            modified,
        });
    }
    Ok((entries, found))
}

/// One folder's entries as a walk takes them: each name, and whether it is a folder (a link is
/// not one: a walk never follows it). An unreadable folder has none.
#[must_use]
pub fn walk_entries(folder: &Path) -> Vec<(String, bool)> {
    let Ok(names) = fs::read_dir(folder) else {
        return Vec::new();
    };
    names
        .filter_map(Result::ok)
        .map(|entry| {
            let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            (entry.file_name().to_string_lossy().into_owned(), folder)
        })
        .collect()
}

/// A file as `files/read` reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Content {
    /// Its size, by `lstat`.
    pub size: u64,
    /// Last modified, milliseconds since the epoch with their fraction.
    pub modified: NonNegative,
    /// SHA-256 of all of it, hex.
    pub hash: String,
    /// All of it when it was no larger than `whole`; else its first `head` bytes.
    pub bytes: Vec<u8>,
}

/// The file at `path` (by `lstat`: a link is not a file), read whole when no larger than
/// `whole` bytes, else hashed as a stream with only its first `head` bytes kept.
///
/// # Errors
/// [`Error::Missing`], [`Error::NotAFile`], or [`Error::Io`].
pub fn read(path: &Path, whole: u64, head: usize) -> Result<Content, Error> {
    let meta = fs::symlink_metadata(path).map_err(Error::io("read", path))?;
    if !meta.is_file() {
        return Err(Error::NotAFile {
            path: path.to_path_buf(),
        });
    }
    let mut file = File::open(path).map_err(Error::io("open", path))?;
    let mut hasher = Sha256::new();
    let small = meta.len() <= whole;
    let keep = if small {
        usize::try_from(meta.len()).unwrap_or(usize::MAX)
    } else {
        head
    };
    let mut bytes = Vec::with_capacity(keep);
    let mut chunk = vec![0_u8; CHUNK_BYTES];
    let mut size = 0_u64;
    loop {
        let read = file.read(&mut chunk).map_err(Error::io("read", path))?;
        let Some(piece) = chunk.get(..read).filter(|piece| !piece.is_empty()) else {
            break;
        };
        hasher.update(piece);
        size = size.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
        let room = if small {
            usize::MAX
        } else {
            head.saturating_sub(bytes.len())
        };
        bytes.extend_from_slice(piece.get(..read.min(room)).unwrap_or_default());
    }
    let modified = modified_ms(&meta).ok_or_else(|| Error::Io {
        op: "stat",
        path: path.to_path_buf(),
        source: std::io::Error::other("a modified time the wire cannot hold"),
    })?;
    Ok(Content {
        size: if small { size } else { meta.len() },
        modified,
        hash: crate::hex(&hasher.finalize()),
        bytes,
    })
}
