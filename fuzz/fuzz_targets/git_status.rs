//! `git status --porcelain=v2 -z` as git (or anything posing as it) writes it (`parse_status`,
//! what the daemon does with every status a Git panel asks for). Whatever the bytes, parsing
//! never panics, keeps at most the cap, and a cap only cuts the uncapped answer short.

#![no_main]

use libfuzzer_sys::fuzz_target;
use localixd_git::parse_status;

fuzz_target!(|data: &[u8]| {
    let (cap, output) = data.split_first().map_or((0, data), |(cap, rest)| (*cap, rest));
    let cap = usize::from(cap % 16);
    let whole = parse_status(output, usize::MAX, |_| true);
    let capped = parse_status(output, cap, |_| true);
    assert!(capped.files.len() <= cap);
    assert_eq!(capped.more, whole.files.len() > cap);
    assert_eq!(capped.files[..], whole.files[..capped.files.len()]);
});
