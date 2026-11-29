//! A session file followed by its offset, over bytes in memory (on a real file being written,
//! with the watch: `crates/fs/tests/fs/sessions.rs`): an append is read as whole lines, a
//! partial line waits for its end; a line longer than the read is passed over once it ends. And
//! properties (V1): any split of the bytes into pieces frames the same lines, a partial line
//! waits; one read is the model's, for any file, offset and limit (`model`, a plain loop over
//! the bytes).

use localixd_files::tail::{Framer, Tail, TailRead};
use proptest::prelude::*;

/// One read of `file` as the file system adapter drives it: each span read whole, or short
/// where the file ends.
fn tail(file: &[u8], from: u64, max: u64) -> Tail {
    let size = u64::try_from(file.len()).unwrap();
    let mut read = TailRead::new(from, max, size);
    while let Some(span) = read.next_read() {
        let start = usize::try_from(span.offset).unwrap().min(file.len());
        let end = start.saturating_add(span.len).min(file.len());
        read.feed(&file[start..end]);
    }
    read.finish()
}

fn lines(tail: &Tail) -> Vec<&str> {
    tail.lines.iter().map(String::as_str).collect()
}

#[test]
fn an_append_is_read_as_whole_lines_a_partial_line_waits_for_its_end() {
    let mut file = b"one\ntwo\nthr".to_vec();
    let first = tail(&file, 0, 1024);
    assert_eq!(
        (lines(&first), first.next, first.skipped),
        (vec!["one", "two"], 8, 0)
    );
    let waiting = tail(&file, 8, 1024);
    assert_eq!((waiting.lines.len(), waiting.next), (0, 8));
    file.extend_from_slice(b"ee\n");
    let rest = tail(&file, 8, 1024);
    assert_eq!((lines(&rest), rest.next), (vec!["three"], 14));
}

#[test]
fn a_line_longer_than_the_read_is_passed_over_once_it_ends() {
    let mut file = vec![b'x'; 300];
    let long = tail(&file, 0, 100);
    assert_eq!((long.lines.len(), long.next), (0, 0));
    file.extend_from_slice(b"\nshort\n");
    let passed = tail(&file, 0, 100);
    assert_eq!(
        (passed.lines.len(), passed.next, passed.skipped),
        (0, 301, 301)
    );
    let after = tail(&file, 301, 100);
    assert_eq!(lines(&after), ["short"]);
}

#[test]
fn a_scan_past_many_chunks_finds_the_end_of_a_very_long_line() {
    let mut file = vec![b'x'; 300_000];
    file.extend_from_slice(b"\nnext\n");
    let passed = tail(&file, 0, 1000);
    assert_eq!((passed.next, passed.skipped), (300_001, 300_001));
}

/// One read of a session file over bytes in memory, written as plainly as it can be: the model
/// the tail is held to.
fn model(file: &[u8], from: u64, max: u64) -> Tail {
    let nothing = Tail {
        lines: Vec::new(),
        next: from,
        skipped: 0,
    };
    let size = file.len() as u64;
    let limit = max.max(1);
    let want = limit.min(size.saturating_sub(from));
    if want == 0 {
        return nothing;
    }
    let start = usize::try_from(from).unwrap();
    let end = start + usize::try_from(want).unwrap();
    let bytes = &file[start..end];
    if let Some(last) = bytes.iter().rposition(|&b| b == b'\n') {
        let text = String::from_utf8_lossy(&bytes[..last]).into_owned();
        let lines = text.split('\n').map(str::to_owned).collect();
        return Tail {
            lines,
            next: from + last as u64 + 1,
            skipped: 0,
        };
    }
    if want < limit {
        return nothing;
    }
    let after = file[end..]
        .iter()
        .position(|&b| b == b'\n')
        .map(|at| from + want + at as u64 + 1);
    after.map_or(nothing, |next| Tail {
        lines: Vec::new(),
        next,
        skipped: next - from,
    })
}

fn bytes() -> impl Strategy<Value = Vec<u8>> {
    let byte = prop_oneof![
        4 => Just(b'\n'),
        8 => b'a'..=b'e',
        1 => Just(0xff_u8),
        1 => Just(0xc3_u8),
        1 => Just(0xa9_u8),
    ];
    prop::collection::vec(byte, 0..400)
}

proptest! {
    #![proptest_config(super::config(1024))]

    /// Any split into pieces frames the same lines as the whole, each decoded alone; the bytes
    /// after the last `\n` wait.
    #[test]
    fn any_split_frames_the_same_lines(
        file in bytes(),
        cuts in prop::collection::vec(0_usize..400, 0..12),
    ) {
        let mut cuts: Vec<usize> = cuts.into_iter().map(|cut| cut.min(file.len())).collect();
        cuts.sort_unstable();
        let mut framer = Framer::new();
        let mut framed = Vec::new();
        let mut at = 0;
        for cut in cuts.into_iter().chain([file.len()]) {
            framer.push(&file[at..cut], &mut framed);
            at = cut;
        }
        let ended = file.iter().rposition(|&b| b == b'\n').map_or(0, |last| last + 1);
        let whole: Vec<String> = file[..ended]
            .split_inclusive(|&b| b == b'\n')
            .map(|line| String::from_utf8_lossy(&line[..line.len() - 1]).into_owned())
            .collect();
        prop_assert_eq!(framed, whole);
        prop_assert_eq!(framer.ended(), ended as u64);
        prop_assert_eq!(framer.waiting(), file.len() - ended);
    }

    /// One read is the model's for any file, offset and limit.
    #[test]
    fn one_read_is_the_models(file in bytes(), from in 0_u64..420, max in 0_u64..300) {
        prop_assert_eq!(tail(&file, from, max), model(&file, from, max));
    }

    /// Following a file read after read, from where each ended, reads every complete line once,
    /// in order, except those passed over as too long.
    #[test]
    fn following_reads_every_line_once(file in bytes(), max in 1_u64..64) {
        let mut next = 0;
        let mut read = Vec::new();
        let mut skipped = 0;
        loop {
            let one = tail(&file, next, max);
            if one.next == next {
                break;
            }
            skipped += one.skipped;
            read.extend(one.lines);
            next = one.next;
        }
        let ended = file.iter().rposition(|&b| b == b'\n').map_or(0, |last| last + 1);
        prop_assert_eq!(next, ended as u64);
        let all: Vec<String> = file[..ended]
            .split_inclusive(|&b| b == b'\n')
            .filter(|line| line.len() as u64 <= max)
            .map(|line| String::from_utf8_lossy(&line[..line.len() - 1]).into_owned())
            .collect();
        prop_assert_eq!(read, all);
        prop_assert!(skipped <= ended as u64);
    }
}
