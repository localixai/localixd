//! The files harnesses keep their sessions in, read as `SessionFilesPort` reads them: which file
//! a path is now (a new `dev` and `ino` under the same path means
//! it was replaced), bytes read at an offset of one open file (`pread`, no seek, nothing kept
//! between calls), a hash of the bytes before an offset (an anchor), and a file's print (which
//! file it is and the hash of its last bytes). Blocking calls: each
//! runs under [`crate::bounded`]. Framing the bytes into lines is `localixd-files`'s `TailRead`,
//! driven over one [`Opened`] file.

use std::fs::{self, File};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::Error;

/// Which file a path is, and how long it was when looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Identity {
    /// The device it is on.
    pub dev: u64,
    /// Its inode on that device.
    pub ino: u64,
    /// Its size in bytes.
    pub size: u64,
}

fn identity(meta: &fs::Metadata) -> Identity {
    Identity {
        dev: meta.dev(),
        ino: meta.ino(),
        size: meta.len(),
    }
}

/// `ENOENT` and `ENOTDIR`: no file there, which the core reads as a deletion.
fn absent(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// The regular file at `path` now (links followed); `None` when there is none.
///
/// # Errors
/// [`Error::Io`] when the machine refuses to say.
pub fn stat(path: &Path) -> Result<Option<Identity>, Error> {
    match fs::metadata(path) {
        Ok(meta) => Ok(meta.is_file().then(|| identity(&meta))),
        Err(error) if absent(&error) => Ok(None),
        Err(error) => Err(Error::io("stat", path)(error)),
    }
}

/// How many of a file's last bytes its [`Print`] hashes: the last 4 KiB.
pub const PRINT_SPAN: u64 = 4096;

/// Which file a path is and how it ends: what the daemon compares to tell whether a session's
/// file changed since it last looked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Print {
    /// Which file, and its size when opened.
    pub identity: Identity,
    /// SHA-256 of its last `min(size, PRINT_SPAN)` bytes, as read from that one open file.
    pub tail: [u8; 32],
}

/// The print of the regular file at `path` (links followed); `None` when there is none.
///
/// # Errors
/// [`Error::Io`] when the machine refuses to open, describe or read it.
pub fn print(path: &Path) -> Result<Option<Print>, Error> {
    let Some(file) = Opened::open(path)? else {
        return Ok(None);
    };
    let size = file.identity.size;
    let start = size.saturating_sub(PRINT_SPAN);
    let mut bytes = vec![0_u8; usize::try_from(size - start).unwrap_or(0)];
    // A file cut while it is read hashes what was there: its print differs from the one before.
    let read = file.read_at(start, &mut bytes)?;
    bytes.truncate(read);
    Ok(Some(Print {
        identity: file.identity,
        tail: Sha256::digest(&bytes).into(),
    }))
}

/// A session file opened for reading, with what it was when opened: every read of one tail or
/// anchor is of this one file, whatever is renamed over its path meanwhile.
#[derive(Debug)]
pub struct Opened {
    file: File,
    path: PathBuf,
    identity: Identity,
}

impl Opened {
    /// The regular file at `path` (links followed); `None` when there is none, or it is not a
    /// regular file.
    ///
    /// # Errors
    /// [`Error::Io`] when the machine refuses to open or describe it.
    pub fn open(path: &Path) -> Result<Option<Self>, Error> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if absent(&error) => return Ok(None),
            Err(error) => return Err(Error::io("open", path)(error)),
        };
        let meta = file.metadata().map_err(Error::io("stat", path))?;
        Ok(meta.is_file().then(|| Self {
            file,
            path: path.to_path_buf(),
            identity: identity(&meta),
        }))
    }

    /// What the file was when opened.
    #[must_use]
    pub const fn identity(&self) -> Identity {
        self.identity
    }

    /// Bytes from `offset` into `into`, as many as fit unless the file ends first: how many.
    ///
    /// # Errors
    /// [`Error::Io`] when the read fails.
    pub fn read_at(&self, offset: u64, into: &mut [u8]) -> Result<usize, Error> {
        let mut filled = 0_usize;
        while let Some(rest) = into.get_mut(filled..).filter(|rest| !rest.is_empty()) {
            let at = offset.saturating_add(u64::try_from(filled).unwrap_or(u64::MAX));
            match self.file.read_at(rest, at) {
                Ok(0) => break,
                Ok(read) => filled = filled.saturating_add(read),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(Error::io("read", &self.path)(error)),
            }
        }
        Ok(filled)
    }

    /// SHA-256, hex, of the bytes from `start` to `end`; `None` when the file, as opened, ends
    /// before `end`, or ends while it is read.
    ///
    /// # Errors
    /// [`Error::Io`] when the read fails.
    pub fn hash_span(&self, start: u64, end: u64) -> Result<Option<String>, Error> {
        if end > self.identity.size || start > end {
            return Ok(None);
        }
        let len = usize::try_from(end - start).unwrap_or(usize::MAX);
        let mut bytes = vec![0_u8; len];
        if self.read_at(start, &mut bytes)? < len {
            return Ok(None);
        }
        Ok(Some(crate::hex(&Sha256::digest(&bytes))))
    }
}
