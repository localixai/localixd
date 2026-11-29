//! `git for-each-ref` in the branch format (`parse_branches`): whatever the text, parsing never
//! panics, answers one branch per non-empty line, and every count is a count the wire carries.

#![no_main]

use libfuzzer_sys::fuzz_target;
use localixd_contracts::wire::MAX_SAFE;
use localixd_git::parse_branches;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let branches = parse_branches(&text);
    assert_eq!(branches.len(), text.split('\n').filter(|line| !line.is_empty()).count());
    for branch in branches {
        assert!(branch.ahead.get() <= MAX_SAFE && branch.behind.get() <= MAX_SAFE);
    }
});
