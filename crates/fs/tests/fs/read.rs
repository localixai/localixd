//! A file read on the machine: text comes with its hash, the one a write names as the version it
//! replaces; binary is said, not sent.

use localixd_contracts::ext::files::FILE_READ_BYTES;
use localixd_files::read::{ReadFile, SNIFF_BYTES, answer};
use localixd_fs::Error;
use localixd_fs::tree::{Content, read};

use super::Folder;

fn answered(content: Content) -> localixd_contracts::ext::files::FilesReadResult {
    let file = ReadFile {
        size: content.size,
        hash: content.hash,
        bytes: content.bytes,
    };
    answer(file, content.modified).unwrap()
}

#[test]
fn text_comes_with_its_hash_and_a_folder_or_nothing_is_refused() {
    let root = Folder::new();
    root.write("docs/a.md", "one");
    let content = read(&root.at("docs/a.md"), FILE_READ_BYTES, SNIFF_BYTES).unwrap();
    let file = answered(content);
    assert_eq!(file.text.as_deref(), Some("one"));
    assert_eq!(file.size.get(), 3);
    // SHA-256 of "one", as `sha256sum` and Node's `digest('hex')` write it.
    assert_eq!(
        file.hash,
        "7692c3ad3540bb803c020b3aee66cd8887123234ea0c6e7143c0add73ff431ed"
    );
    assert!(!file.binary && !file.too_large);
    assert!(matches!(
        read(&root.at("docs"), FILE_READ_BYTES, SNIFF_BYTES),
        Err(Error::NotAFile { .. })
    ));
    assert!(matches!(
        read(&root.at("gone.md"), FILE_READ_BYTES, SNIFF_BYTES),
        Err(Error::Missing { .. })
    ));
}

#[test]
fn binary_is_said_not_sent() {
    let root = Folder::new();
    std::fs::write(root.at("b.bin"), [1_u8, 0, 2]).unwrap();
    let file = answered(read(&root.at("b.bin"), FILE_READ_BYTES, SNIFF_BYTES).unwrap());
    assert!(file.binary);
    assert_eq!(file.text, None);
}

#[test]
fn a_file_past_the_limit_is_hashed_whole_its_first_bytes_kept() {
    let root = Folder::new();
    let path = root.write("big.txt", &"y".repeat(300_000));
    let whole = read(&path, u64::MAX, SNIFF_BYTES).unwrap();
    let cut = read(&path, 1000, SNIFF_BYTES).unwrap();
    assert_eq!(cut.hash, whole.hash, "hashed as a stream, all of it");
    assert_eq!((cut.size, cut.bytes.len()), (300_000, SNIFF_BYTES));
    assert_eq!(cut.bytes[..], whole.bytes[..SNIFF_BYTES]);
}

#[test]
fn a_link_is_not_a_file_to_read() {
    let root = Folder::new();
    let target = root.write("t.txt", "t");
    root.link("l.txt", &target);
    assert!(matches!(
        read(&root.at("l.txt"), FILE_READ_BYTES, SNIFF_BYTES),
        Err(Error::NotAFile { .. })
    ));
}
