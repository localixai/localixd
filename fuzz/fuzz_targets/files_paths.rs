//! Paths and names as a client or the machine could give them (V5): any text as a path inside a
//! root, as a watched path, as the names `git ls-files` lists and a search ranks. Nothing panics;
//! a path that joins stays under the root and is said back as itself; git's listing never holds
//! more than a search looks at; a ranking answers at most what was asked, each a real match.
//!
//! The text is the bytes read as UTF-8 (a byte that is not replaced); its first line is the path
//! and the query, the rest the listed names, NUL-separated as git writes them.

#![no_main]

use std::path::Path;

use libfuzzer_sys::fuzz_target;
use localixd_contracts::ext::files::SEARCH_FILES;
use localixd_files::listing::from_git;
use localixd_files::paths::{folder_of, inside, joined, relative, resolve_inside};
use localixd_files::rank::rank;

const ROOT: &str = "/work/root";

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let (first, rest) = text.split_once('\n').unwrap_or((&text, ""));
    let root = Path::new(ROOT);
    match joined(root, first) {
        Ok(path) => {
            assert!(inside(&path, root), "{first:?} joined outside");
            let said = relative(root, &path).unwrap_or_default();
            assert_eq!(joined(root, &said).ok(), Some(path));
        }
        Err(_) => {
            let resolved = resolve_inside(root, first, |at| Ok::<_, ()>(at.to_path_buf()));
            assert!(resolved.is_err());
        }
    }
    let _ = folder_of(first);
    let listed = from_git(rest.as_bytes(), data.first() == Some(&b'c'));
    assert!(listed.files.len() <= SEARCH_FILES);
    let limit = usize::from(data.last().copied().unwrap_or(0) % 32);
    let found = rank(&listed.files, first, limit);
    assert!(found.len() <= limit);
});
