//! A harness's session file followed by its byte offset: whole lines only, a line still being
//! written left for a later read, and a
//! line longer than the read passed over once it has ended, so the next read never stalls on it.
//!
//! Sans-IO: [`Framer`] cuts bytes fed in any pieces into lines; [`TailRead`] is one read of the
//! file as a machine that names each span it wants ([`TailRead::next_read`]) and is fed the bytes
//! read there, which the file system adapter reads at that offset from one open file.

/// How much a scan for the end of a line too long to return reads at a time.
pub const SCAN_BYTES: usize = 64 * 1024;

const NEWLINE: u8 = b'\n';

/// Lines out of bytes fed in any pieces: each complete line, without its `\n`, decoded as
/// UTF-8 the way `TextDecoder` decodes (a byte that is not UTF-8 replaced); what follows the last
/// `\n` waits for the rest of its line.
#[derive(Debug, Clone, Default)]
pub struct Framer {
    partial: Vec<u8>,
    ended: u64,
}

fn line_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl Framer {
    /// No bytes yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes `bytes`, pushing every line they complete onto `lines`.
    pub fn push(&mut self, bytes: &[u8], lines: &mut Vec<String>) {
        let mut rest = bytes;
        while let Some(at) = rest.iter().position(|&byte| byte == NEWLINE) {
            let (line, after) = rest.split_at(at);
            // The line's bytes with its `\n`: those waiting from earlier pieces, and these.
            let line_bytes = as_u64(self.partial.len().saturating_add(at)).saturating_add(1);
            if self.partial.is_empty() {
                lines.push(line_of(line));
            } else {
                self.partial.extend_from_slice(line);
                lines.push(line_of(&self.partial));
                self.partial.clear();
            }
            self.ended = self.ended.saturating_add(line_bytes);
            rest = after.get(1..).unwrap_or_default();
        }
        self.partial.extend_from_slice(rest);
    }

    /// The bytes taken so far that end a line (through the last `\n`).
    #[must_use]
    pub const fn ended(&self) -> u64 {
        self.ended
    }

    /// The bytes after the last `\n`, waiting for the rest of their line.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.partial.len()
    }
}

fn as_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

/// Bytes to read: `len` of them at `offset`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadAt {
    /// Where.
    pub offset: u64,
    /// How many, at most.
    pub len: usize,
}

/// One read's lines, and where the next read starts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tail {
    /// Each complete line, without its `\n`.
    pub lines: Vec<String>,
    /// The byte after the last line returned (or passed over); `from` when nothing was complete.
    pub next: u64,
    /// Bytes of a line longer than the read, passed over unread: none of it is in `lines`.
    pub skipped: u64,
}

#[derive(Debug, Clone)]
enum Phase {
    /// Reading the window: up to `limit` bytes from `from`.
    Window {
        want: u64,
        read: u64,
    },
    /// No line ended in a full window: looking for the end of the long line from `at`.
    Scan {
        at: u64,
    },
    Done,
}

/// The complete lines from byte `from` of a file `size` bytes long (as opened), reading at most
/// `max` bytes of lines.
#[derive(Debug, Clone)]
pub struct TailRead {
    from: u64,
    limit: u64,
    size: u64,
    framer: Framer,
    lines: Vec<String>,
    phase: Phase,
    passed: Option<u64>,
}

impl TailRead {
    /// A read from `from` of at most `max` bytes (at least 1) of a file now `size` bytes long.
    #[must_use]
    pub fn new(from: u64, max: u64, size: u64) -> Self {
        let limit = max.max(1);
        let want = limit.min(size.saturating_sub(from));
        let phase = if want == 0 {
            Phase::Done
        } else {
            Phase::Window { want, read: 0 }
        };
        Self {
            from,
            limit,
            size,
            framer: Framer::new(),
            lines: Vec::new(),
            phase,
            passed: None,
        }
    }

    /// The bytes to read next; `None` once the read is over.
    #[must_use]
    pub fn next_read(&self) -> Option<ReadAt> {
        let (offset, len) = match self.phase {
            Phase::Window { want, read } => (self.from.saturating_add(read), want - read),
            Phase::Scan { at } => (at, self.size.saturating_sub(at).min(as_u64(SCAN_BYTES))),
            Phase::Done => return None,
        };
        Some(ReadAt {
            offset,
            len: usize::try_from(len).unwrap_or(usize::MAX),
        })
    }

    /// The bytes read where [`TailRead::next_read`] said; fewer than it asked (none at all) means
    /// the file ends there now.
    pub fn feed(&mut self, bytes: &[u8]) {
        let asked = self.next_read().map_or(0, |read| as_u64(read.len));
        let got = as_u64(bytes.len()).min(asked);
        let bytes = bytes
            .get(..usize::try_from(got).unwrap_or(usize::MAX))
            .unwrap_or(bytes);
        self.phase = match self.phase {
            Phase::Window { want, read } => {
                self.framer.push(bytes, &mut self.lines);
                let read = read.saturating_add(got);
                if got == asked && read < want {
                    Phase::Window { want, read }
                } else if self.framer.ended() > 0 || read < self.limit {
                    // A line ended, or nothing ended in a window short of `max`: the line is
                    // still being written.
                    Phase::Done
                } else {
                    self.scan_from(self.from.saturating_add(read))
                }
            }
            Phase::Scan { at } => match bytes.iter().position(|&byte| byte == NEWLINE) {
                Some(found) => {
                    self.passed = Some(at.saturating_add(as_u64(found)).saturating_add(1));
                    Phase::Done
                }
                None if got == asked => self.scan_from(at.saturating_add(got)),
                None => Phase::Done,
            },
            Phase::Done => Phase::Done,
        };
    }

    /// The scan for the long line's end from `at`, over once the file ends.
    const fn scan_from(&self, at: u64) -> Phase {
        if at < self.size {
            Phase::Scan { at }
        } else {
            Phase::Done
        }
    }

    /// What the read found.
    #[must_use]
    pub fn finish(self) -> Tail {
        match self.passed {
            Some(next) => Tail {
                lines: Vec::new(),
                next,
                skipped: next.saturating_sub(self.from),
            },
            None => Tail {
                next: self.from.saturating_add(self.framer.ended()),
                lines: self.lines,
                skipped: 0,
            },
        }
    }
}
