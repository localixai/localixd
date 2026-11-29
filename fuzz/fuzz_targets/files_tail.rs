//! A harness's session file as another program writes it (V5): any bytes, read from any offset
//! with any limit, and cut into any pieces. Nothing panics; one read ends within the file, never
//! before where it began, and returns lines without `\n`; the framer cuts the same lines out of
//! the bytes whatever the pieces they come in.
//!
//! The first four bytes pick the read: the offset (byte 0, scaled into the file), the limit
//! (bytes 1-2), and the size of the pieces the framer is fed (byte 3, at least 1); the rest is
//! the file.

#![no_main]

use libfuzzer_sys::fuzz_target;
use localixd_files::tail::{Framer, TailRead};

fn framed(file: &[u8], piece: usize) -> (Vec<String>, u64, usize) {
    let mut framer = Framer::new();
    let mut lines = Vec::new();
    for chunk in file.chunks(piece.max(1)) {
        framer.push(chunk, &mut lines);
    }
    (lines, framer.ended(), framer.waiting())
}

fuzz_target!(|data: &[u8]| {
    let Some((head, file)) = data.split_at_checked(4) else {
        return;
    };
    let size = file.len() as u64;
    let from = u64::from(head[0]) * (size + 2) / 255;
    let max = u64::from(u16::from_le_bytes([head[1], head[2]]));
    let mut read = TailRead::new(from, max, size);
    while let Some(span) = read.next_read() {
        let start = usize::try_from(span.offset)
            .unwrap_or(usize::MAX)
            .min(file.len());
        let end = start.saturating_add(span.len).min(file.len());
        read.feed(&file[start..end]);
    }
    let tail = read.finish();
    assert!(tail.next >= from && (tail.next == from || tail.next <= size));
    assert!(tail.skipped <= tail.next - from);
    assert!(tail.lines.iter().all(|line| !line.contains('\n')));
    assert!(tail.lines.is_empty() || tail.skipped == 0);

    let whole = framed(file, file.len());
    assert_eq!(framed(file, usize::from(head[3])), whole);
    assert_eq!(whole.1 + whole.2 as u64, size);
});
