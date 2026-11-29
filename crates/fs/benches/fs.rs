//! The file system adapter's hot path, with a budget (V7, test-criterion-bench): a call slower
//! than its budget fails `cargo bench -p localixd-fs` (the gate is `localixd-bench`'s).
//!
//! A 21 MB session file (the largest harness session file on the machine that set the budget)
//! followed from its start to its end as the shell follows one when a session's history is
//! opened: one open file, `pread` of 1 MiB at a time, each read framed into lines by
//! `localixd-files`'s `TailRead`. A person waits on it, on the blocking pool rather than the
//! shell's task; 200 ms for all of it. The file is in the page cache after the first run, as a
//! session file being written is: this measures the daemon's work, not the disk.
//!
//! An anchor (SHA-256 of the 4 KiB before an offset, a fresh open each time), asked for every
//! session file a change names: 1 ms.

use std::hint::black_box;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_files::read::anchor_span;
use localixd_files::tail::TailRead;
use localixd_fs::session::Opened;

/// Measured: 12.5 ms (median; an Apple silicon laptop, 2026-11-28, `cargo bench`).
const TAIL: Duration = Duration::from_millis(200);
/// Measured: 14 µs (median, same run).
const ANCHOR: Duration = Duration::from_millis(1);

const SESSION_BYTES: usize = 21 * 1024 * 1024;
const READ_BYTES: u64 = 1024 * 1024;

#[expect(clippy::panic, reason = "a bench cannot measure a file it cannot make")]
fn must<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("the bench's file failed: {error}"))
}

/// A session file of JSON lines of the sizes a harness writes: most short, some long.
fn session(path: &Path) {
    let mut file = std::io::BufWriter::new(must(std::fs::File::create(path)));
    let (mut n, mut written) = (0_usize, 0_usize);
    while written < SESSION_BYTES {
        let pad = if n.is_multiple_of(10) { 3000 } else { 200 };
        let line = format!(
            "{{\"type\":\"assistant\",\"n\":{n},\"text\":\"{}é\"}}\n",
            "x".repeat(pad)
        );
        must(file.write_all(line.as_bytes()));
        written += line.len();
        n += 1;
    }
    must(file.flush());
}

fn follow(path: &Path, buffer: &mut Vec<u8>) -> usize {
    let Some(opened) = must(Opened::open(path)) else {
        return 0;
    };
    let size = opened.identity().size;
    let (mut next, mut lines) = (0_u64, 0_usize);
    loop {
        let mut read = TailRead::new(next, READ_BYTES, size);
        while let Some(span) = read.next_read() {
            buffer.resize(span.len, 0);
            let got = must(opened.read_at(span.offset, buffer));
            read.feed(buffer.get(..got).unwrap_or_default());
        }
        let tail = read.finish();
        if tail.next == next {
            return lines;
        }
        lines += tail.lines.len();
        next = tail.next;
    }
}

fn anchor(path: &Path, at: u64) -> Option<String> {
    let opened = must(Opened::open(path))?;
    let span = anchor_span(at);
    must(opened.hash_span(span.start, span.end()))
}

fn main() -> ExitCode {
    let dir = must(tempfile::TempDir::new());
    let path = dir.path().join("session.jsonl");
    session(&path);
    let mut bench = Bench::from_args();
    let mut buffer = Vec::with_capacity(1024 * 1024);
    bench.measure(
        "tail: a 21 MB session file followed, 1 MiB a read",
        TAIL,
        || {
            black_box(follow(black_box(&path), &mut buffer));
        },
    );
    bench.measure("anchor: the 4 KiB before an offset hashed", ANCHOR, || {
        black_box(anchor(black_box(&path), 10 * 1024 * 1024));
    });
    bench.finish()
}
