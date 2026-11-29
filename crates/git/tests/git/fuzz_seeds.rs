//! The git fuzz targets' seeds (`fuzz/corpus/git_*`), run on stable with each target's property
//! (V5), so the corpus a fuzzing run starts from stays meaningful as the parsers change.

use localixd_git::{parse_branches, parse_log, parse_status};

fn seeds(target: &str) -> Vec<Vec<u8>> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/corpus")
        .join(target);
    let seeds: Vec<Vec<u8>> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect();
    assert!(!seeds.is_empty(), "no seeds for {target}");
    seeds
}

#[test]
fn every_status_seed_holds_the_targets_property() {
    let mut files = 0;
    for data in seeds("git_status") {
        let (cap, output) = data
            .split_first()
            .map_or((0, &data[..]), |(cap, rest)| (*cap, rest));
        let cap = usize::from(cap % 16);
        let whole = parse_status(output, usize::MAX, |_| true);
        let capped = parse_status(output, cap, |_| true);
        assert!(capped.files.len() <= cap);
        assert_eq!(capped.more, whole.files.len() > cap);
        assert_eq!(capped.files[..], whole.files[..capped.files.len()]);
        files += whole.files.len();
    }
    assert!(files >= 9, "the seeds reach every kind of record: {files}");
}

#[test]
fn every_branch_and_log_seed_reads() {
    for data in seeds("git_branches") {
        let text = String::from_utf8_lossy(&data);
        let branches = parse_branches(&text);
        assert_eq!(branches.len(), 3);
        assert!(branches.iter().any(|branch| branch.gone));
    }
    for data in seeds("git_log") {
        assert_eq!(parse_log(&String::from_utf8_lossy(&data)).len(), 2);
    }
}
