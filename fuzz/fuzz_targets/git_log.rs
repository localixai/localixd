//! `git log` in the commit format (`parse_log`): whatever the text, parsing never panics, and no
//! commit's field holds the separators it was split by.

#![no_main]

use libfuzzer_sys::fuzz_target;
use localixd_git::parse_log;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    for commit in parse_log(&text) {
        for field in [&commit.hash, &commit.subject, &commit.author] {
            assert!(!field.contains(['\0', '\u{1e}']));
        }
        assert!(!commit.date.contains('\u{1e}'));
    }
});
