//! A session file's print (the file's identity, size and last bytes):
//! one unchanged file prints the same, and every way a harness or a person changes it prints
//! otherwise.

use std::fs::OpenOptions;
use std::io::Write;

use localixd_fs::session::{PRINT_SPAN, print};
use sha2::{Digest, Sha256};

use super::Folder;

#[test]
fn nothing_there_has_no_print() {
    let root = Folder::new();
    assert_eq!(print(&root.at("none.jsonl")).unwrap(), None);
    std::fs::create_dir_all(root.at("dir")).unwrap();
    assert_eq!(print(&root.at("dir")).unwrap(), None);
}

#[test]
fn an_unchanged_file_prints_the_same() {
    let root = Folder::new();
    let path = root.write("a.jsonl", "{\"a\":1}\n");
    assert_eq!(print(&path).unwrap(), print(&path).unwrap());
}

#[test]
fn an_append_a_rewrite_and_a_replacement_each_print_otherwise() {
    let root = Folder::new();
    let path = root.write("a.jsonl", "hello\n");
    let first = print(&path).unwrap().unwrap();
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(b"more\n").unwrap();
    let appended = print(&path).unwrap().unwrap();
    assert_ne!(appended, first);
    assert_eq!(appended.identity.size, 11);
    // The same size, other bytes.
    std::fs::write(&path, "HELLO\nMORE\n").unwrap();
    let rewritten = print(&path).unwrap().unwrap();
    assert_eq!(rewritten.identity.size, appended.identity.size);
    assert_ne!(rewritten.tail, appended.tail);
    // The same bytes in another file renamed over the path.
    let other = root.write("b.jsonl", "HELLO\nMORE\n");
    std::fs::rename(&other, &path).unwrap();
    let replaced = print(&path).unwrap().unwrap();
    assert_eq!(replaced.tail, rewritten.tail);
    assert_ne!(replaced.identity.ino, rewritten.identity.ino);
}

#[test]
fn only_the_last_span_is_hashed() {
    let root = Folder::new();
    let span = usize::try_from(PRINT_SPAN).unwrap();
    let mut text = "x".repeat(10);
    text.push_str(&"y".repeat(span));
    let path = root.write("long.jsonl", &text);
    let printed = print(&path).unwrap().unwrap();
    let tail: [u8; 32] = Sha256::digest("y".repeat(span).as_bytes()).into();
    assert_eq!(printed.tail, tail);
    assert_eq!(printed.identity.size, u64::try_from(text.len()).unwrap());
}
