//! The fuzz targets' seeds, run on stable with each target's property (V5): every seed in
//! `fuzz/corpus/files_tail` and `fuzz/corpus/files_paths` holds, so the corpus a fuzzing run
//! starts from stays meaningful as the code changes. The properties are the targets'
//! (`fuzz/fuzz_targets/files_tail.rs`, `files_paths.rs`), each assertion the same.

use std::path::{Path, PathBuf};

use localixd_contracts::ext::files::SEARCH_FILES;
use localixd_files::listing::from_git;
use localixd_files::paths::{inside, joined, relative};
use localixd_files::rank::rank;
use localixd_files::tail::{Framer, TailRead};

fn seeds(target: &str) -> Vec<Vec<u8>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/corpus")
        .join(target);
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    found.sort();
    let seeds: Vec<Vec<u8>> = found
        .iter()
        .map(|path| std::fs::read(path).unwrap())
        .collect();
    assert!(seeds.len() >= 3, "{target}: {} seeds", seeds.len());
    seeds
}

fn framed(file: &[u8], piece: usize) -> (Vec<String>, u64, usize) {
    let mut framer = Framer::new();
    let mut lines = Vec::new();
    for chunk in file.chunks(piece.max(1)) {
        framer.push(chunk, &mut lines);
    }
    (lines, framer.ended(), framer.waiting())
}

#[test]
fn every_tail_seed_reads_within_its_file_and_frames_alike_in_any_pieces() {
    let mut lines = 0;
    for data in seeds("files_tail") {
        let (head, file) = data.split_at(4);
        let size = file.len() as u64;
        let from = u64::from(head[0]) * (size + 2) / 255;
        let max = u64::from(u16::from_le_bytes([head[1], head[2]]));
        let mut read = TailRead::new(from, max, size);
        while let Some(span) = read.next_read() {
            let start = usize::try_from(span.offset).unwrap().min(file.len());
            let end = start.saturating_add(span.len).min(file.len());
            read.feed(&file[start..end]);
        }
        let tail = read.finish();
        assert!(tail.next >= from && (tail.next == from || tail.next <= size));
        assert!(tail.skipped <= tail.next - from);
        assert!(tail.lines.iter().all(|line| !line.contains('\n')));
        let whole = framed(file, file.len());
        assert_eq!(framed(file, usize::from(head[3])), whole);
        assert_eq!(whole.1 + whole.2 as u64, size);
        lines += whole.0.len();
    }
    assert!(lines > 0, "the seeds frame some lines");
}

#[test]
fn every_paths_seed_joins_inside_its_root_and_ranks_within_its_limit() {
    let root = Path::new("/work/root");
    for data in seeds("files_paths") {
        let text = String::from_utf8_lossy(&data);
        let (first, rest) = text.split_once('\n').unwrap_or((&text, ""));
        if let Ok(path) = joined(root, first) {
            assert!(inside(&path, root));
            let said = relative(root, &path).unwrap_or_default();
            assert_eq!(joined(root, &said).ok(), Some(path));
        }
        let listed = from_git(rest.as_bytes(), data.first() == Some(&b'c'));
        assert!(listed.files.len() <= SEARCH_FILES);
        let limit = usize::from(data.last().copied().unwrap_or(0) % 32);
        assert!(rank(&listed.files, first, limit).len() <= limit);
    }
}
