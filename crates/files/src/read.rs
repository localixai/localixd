//! What a bounded read of a file reads, and what its bytes mean. The file system adapter reads
//! the span a plan names (off the async threads,
//! given up on after the daemon's 2 s); what to send is decided here.

use localixd_contracts::ext::files::{FILE_READ_BYTES, FilesReadResult};
use localixd_contracts::wire::{Count, NonNegative, WireError};

/// How much of a file is looked at to tell text from binary: a NUL byte in it means binary.
pub const SNIFF_BYTES: usize = 8000;

/// The bytes an anchor hashes, ending at its offset.
pub const ANCHOR_BYTES: u64 = 4096;

/// Whether `head` (a file's first bytes) is text: no NUL in its first [`SNIFF_BYTES`].
#[must_use]
pub fn is_text(head: &[u8]) -> bool {
    !head.iter().take(SNIFF_BYTES).any(|&byte| byte == 0)
}

/// How a file of `size` bytes is read for `files/read`: whole up to [`FILE_READ_BYTES`]; past it,
/// hashed as a stream and only its first [`SNIFF_BYTES`] kept, its text not sent.
#[must_use]
pub const fn read_whole(size: u64) -> bool {
    size <= FILE_READ_BYTES
}

/// A span of a file: `len` bytes from `start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The first byte.
    pub start: u64,
    /// How many bytes.
    pub len: u64,
}

impl Span {
    /// The byte after its last.
    #[must_use]
    pub const fn end(self) -> u64 {
        self.start.saturating_add(self.len)
    }
}

/// The span an anchor at `at` hashes: the [`ANCHOR_BYTES`] ending there, fewer near the start.
/// The read is refused (no anchor) when the file, as opened, ends before `at`.
#[must_use]
pub const fn anchor_span(at: u64) -> Span {
    let start = at.saturating_sub(ANCHOR_BYTES);
    Span {
        start,
        len: at.saturating_sub(start),
    }
}

/// A file as the adapter read it for `files/read`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadFile {
    /// Its size when it was opened.
    pub size: u64,
    /// SHA-256 of all of it, hex.
    pub hash: String,
    /// All of it when [`read_whole`] said so, else its first [`SNIFF_BYTES`].
    pub bytes: Vec<u8>,
}

/// `files/read`'s answer for `file`, modified at `modified` (milliseconds since the epoch, with
/// their fraction as `stat` gives it): text when it is text and no larger than
/// [`FILE_READ_BYTES`], decoded as `TextDecoder` does (a byte that is not UTF-8 replaced).
///
/// # Errors
/// A size past what the wire's numbers hold (2^53 bytes), which no file has.
pub fn answer(file: ReadFile, modified: NonNegative) -> Result<FilesReadResult, WireError> {
    let binary = !is_text(&file.bytes);
    let too_large = !read_whole(file.size);
    let size = Count::new(file.size)?;
    let text = (!binary && !too_large).then(|| match String::from_utf8(file.bytes) {
        Ok(text) => text,
        Err(bytes) => String::from_utf8_lossy(bytes.as_bytes()).into_owned(),
    });
    Ok(FilesReadResult {
        size,
        modified,
        hash: file.hash,
        text,
        binary,
        too_large,
        meta: None,
    })
}
