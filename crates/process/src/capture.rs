//! Bounded captures of a child's output (S6): the head of its standard output (what an answer
//! is read from), the tail of its error output in bytes (what a refusal quotes from the end), and
//! the last lines of a harness's error output (what it said before it ended).

use std::collections::VecDeque;

use tokio::io::{AsyncRead, AsyncReadExt};

/// Reads `pipe` into `into` until it ends or more than `limit` bytes came; whether it was cut,
/// `into` then holding exactly `limit` bytes. What was read stays in `into` should the read be
/// dropped at a deadline.
pub(crate) async fn head(
    pipe: impl AsyncRead + Unpin,
    limit: usize,
    into: &mut Vec<u8>,
) -> std::io::Result<bool> {
    let wanted = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
    pipe.take(wanted).read_to_end(into).await?;
    let cut = into.len() > limit;
    into.truncate(limit);
    Ok(cut)
}

/// Reads `pipe` to its end, keeping nothing; whether more than `limit` bytes came (then it stops
/// reading at once, so a child that writes without end is cut there).
pub(crate) async fn count(mut pipe: impl AsyncRead + Unpin, limit: usize) -> std::io::Result<bool> {
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total = 0usize;
    loop {
        let read = pipe.read(&mut buffer).await?;
        if read == 0 {
            return Ok(false);
        }
        total = total.saturating_add(read);
        if total > limit {
            return Ok(true);
        }
    }
}

/// The last `limit` bytes of what was pushed.
#[derive(Debug, Clone)]
pub(crate) struct Tail {
    bytes: Vec<u8>,
    limit: usize,
}

impl Tail {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(limit.min(4096)),
            limit,
        }
    }

    /// Keeps `chunk`'s bytes, dropping the oldest once there are twice the limit (each byte is
    /// moved at most once, so keeping is linear in what came).
    pub(crate) fn push(&mut self, chunk: &[u8]) {
        let start = chunk.len().saturating_sub(self.limit);
        self.bytes
            .extend_from_slice(chunk.get(start..).unwrap_or_default());
        if self.bytes.len() > self.limit.saturating_mul(2) {
            let over = self.bytes.len() - self.limit;
            self.bytes.drain(..over);
        }
    }

    /// The last `limit` bytes.
    pub(crate) fn into_bytes(mut self) -> Vec<u8> {
        let over = self.bytes.len().saturating_sub(self.limit);
        self.bytes.drain(..over);
        self.bytes
    }
}

/// Reads `pipe` to its end into `tail`, through one buffer.
pub(crate) async fn tail(mut pipe: impl AsyncRead + Unpin, tail: &mut Tail) -> std::io::Result<()> {
    let mut chunk = vec![0_u8; 16 * 1024];
    loop {
        let read = pipe.read(&mut chunk).await?;
        let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else {
            return Ok(());
        };
        tail.push(bytes);
    }
}

/// The longest line kept whole; past it a line is cut (a harness that prints a megabyte on one
/// line keeps its first 2 KiB).
const LINE_BYTES: usize = 2048;

/// The last `count` non-blank lines of what was pushed, a line split across chunks joined
/// back into one.
#[derive(Debug, Clone)]
pub(crate) struct Lines {
    kept: VecDeque<String>,
    count: usize,
    partial: Vec<u8>,
}

impl Lines {
    pub(crate) fn new(count: usize) -> Self {
        Self {
            kept: VecDeque::with_capacity(count.min(64)),
            count,
            partial: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) {
        let mut rest = chunk;
        while let Some(end) = rest.iter().position(|&b| b == b'\n') {
            self.extend(rest.get(..end).unwrap_or_default());
            self.line();
            rest = rest.get(end + 1..).unwrap_or_default();
        }
        self.extend(rest);
    }

    fn extend(&mut self, bytes: &[u8]) {
        let room = LINE_BYTES.saturating_sub(self.partial.len());
        self.partial
            .extend_from_slice(bytes.get(..room.min(bytes.len())).unwrap_or_default());
    }

    fn line(&mut self) {
        let line = String::from_utf8_lossy(&self.partial).into_owned();
        self.partial.clear();
        if line.trim().is_empty() || self.count == 0 {
            return;
        }
        if self.kept.len() == self.count {
            self.kept.pop_front();
        }
        self.kept.push_back(line);
    }

    /// The lines kept, the last one even without its newline, joined by newlines.
    pub(crate) fn text(mut self) -> String {
        self.line();
        Vec::from(self.kept).join("\n")
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn chunked(bytes: &[u8], cuts: &[usize]) -> Vec<Vec<u8>> {
        let mut chunks = Vec::new();
        let mut rest = bytes;
        for cut in cuts {
            let (chunk, after) = rest.split_at((*cut).min(rest.len()));
            chunks.push(chunk.to_vec());
            rest = after;
        }
        chunks.push(rest.to_vec());
        chunks
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

        /// The model: the last `limit` bytes of everything, however it was chunked.
        #[test]
        fn a_tail_keeps_the_last_bytes_however_they_came(bytes in prop::collection::vec(any::<u8>(), 0..2000), cuts in prop::collection::vec(0..300_usize, 0..12), limit in 0..400_usize) {
            let mut tail = Tail::new(limit);
            for chunk in chunked(&bytes, &cuts) {
                tail.push(&chunk);
                prop_assert!(tail.bytes.len() <= limit.saturating_mul(2).max(limit) + limit);
            }
            let start = bytes.len().saturating_sub(limit);
            prop_assert_eq!(tail.into_bytes(), bytes[start..].to_vec());
        }

        /// The model: the text split on newlines whole, blank lines dropped, each line cut at
        /// its first `LINE_BYTES`, the last `count` kept.
        #[test]
        fn lines_are_the_last_non_blank_ones_however_they_came(text in "[a b\n]{0,300}", cuts in prop::collection::vec(0..40_usize, 0..12), count in 0..6_usize) {
            let mut lines = Lines::new(count);
            for chunk in chunked(text.as_bytes(), &cuts) {
                lines.push(&chunk);
            }
            let kept: Vec<&str> = text.split('\n').filter(|line| !line.trim().is_empty()).collect();
            let want = kept[kept.len().saturating_sub(count)..].join("\n");
            prop_assert_eq!(lines.text(), if count == 0 { String::new() } else { want });
        }
    }

    #[test]
    fn a_long_line_keeps_its_start() {
        let mut lines = Lines::new(2);
        lines.push(&vec![b'x'; 10_000]);
        lines.push(b"\nlast");
        let text = lines.text();
        assert_eq!(text.len(), LINE_BYTES + 1 + 4);
        assert!(text.ends_with("\nlast"));
    }
}
