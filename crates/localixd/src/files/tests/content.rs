//! A file read and written, a folder listed, through the shell: a link out of the root is
//! refused, for a file and for a new file under it (through the calls; the guard alone is
//! `crates/fs/tests/fs/guard.rs`); a folder listing's refusals (its order is
//! `crates/fs/tests/fs/list.rs`); text comes with its hash and a write names the hash it
//! replaces; of two writes from one version one wins and the other is a conflict (one after the
//! other: that two writes of a file never run at once is the core's); bytes that are not text
//! are written as they are, with the hash a read gives.

use localixd_contracts::ext::files::WriteContent;
use localixd_contracts::wire::Base64;
use localixd_core::{FilesDone, FilesOp};

use super::{Files, Folder, path};

fn write(at: &str, text: &str, base: Option<&str>) -> FilesOp {
    FilesOp::Write {
        path: path(at),
        content: WriteContent::Text(text.to_owned()),
        base: base.map(str::to_owned),
    }
}

fn write_bytes(at: &str, bytes: &[u8], base: Option<&str>) -> FilesOp {
    FilesOp::Write {
        path: path(at),
        content: WriteContent::Data(Base64::new(bytes.to_vec())),
        base: base.map(str::to_owned),
    }
}

fn hash(done: FilesDone) -> String {
    match done {
        FilesDone::Written(written) => written.hash,
        FilesDone::Read(read) => read.hash,
        other @ (FilesDone::Listed(_) | FilesDone::Changed | FilesDone::Found(_)) => {
            panic!("not a write or a read: {other:?}")
        }
    }
}

#[tokio::test]
async fn a_link_out_of_the_root_is_refused_for_a_file_and_for_a_new_file_under_it() {
    let (root, outside) = (Folder::new(), Folder::new());
    outside.write("secret", "no");
    root.link("out", &outside.path);
    root.link("leak", &outside.at("secret"));
    let files = Files::start();
    let read = |at: &str| FilesOp::Read { path: path(at) };
    assert_eq!(
        files.said(&root, read("out/secret")).await,
        "outside out/secret"
    );
    assert_eq!(files.said(&root, read("leak")).await, "outside leak");
    let new = write("out/new/file", "no", None);
    assert_eq!(files.said(&root, new).await, "outside out/new/file");
    assert_eq!(
        files.said(&root, write("a/new/file", "yes", None)).await,
        "ok"
    );
    assert_eq!(root.text("a/new/file"), "yes");
    assert_eq!(
        files.said(&root, write("out/x", "no", None)).await,
        "outside out/x"
    );
    assert!(!outside.at("x").exists());
}

#[tokio::test]
async fn folders_first_then_names_as_people_sort_them_links_listed_not_followed() {
    let (root, outside) = (Folder::new(), Folder::new());
    root.link("link", &outside.path);
    root.write("a10.txt", "1");
    root.write("a2.txt", "22");
    std::fs::create_dir(root.at("src")).unwrap();
    let files = Files::start();
    let listed = files
        .call(&root, FilesOp::List { path: path("") })
        .await
        .unwrap();
    let FilesDone::Listed(listed) = listed else {
        panic!("not a listing: {listed:?}");
    };
    let names: Vec<&str> = listed.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        (names, listed.truncated),
        (vec!["src", "a2.txt", "a10.txt", "link"], false)
    );
    let list = |at: &str| FilesOp::List { path: path(at) };
    assert_eq!(files.said(&root, list("nope")).await, "missing nope");
    assert_eq!(
        files.said(&root, list("a2.txt")).await,
        "not-a-folder a2.txt"
    );
}

#[tokio::test]
async fn text_comes_with_its_hash_a_write_names_the_hash_it_replaces() {
    let root = Folder::new();
    let files = Files::start();
    let made = hash(
        files
            .call(&root, write("docs/a.md", "one", None))
            .await
            .unwrap(),
    );
    let read = FilesOp::Read {
        path: path("docs/a.md"),
    };
    let FilesDone::Read(first) = files.call(&root, read.clone()).await.unwrap() else {
        panic!("not a read");
    };
    let text = (first.text.as_deref(), first.size.get(), first.binary);
    assert_eq!(
        (text, first.hash.as_str()),
        ((Some("one"), 3, false), made.as_str())
    );
    let again = write("docs/a.md", "two", None);
    assert_eq!(files.said(&root, again).await, "conflict docs/a.md");
    let stale = write("docs/a.md", "two", Some("stale"));
    assert_eq!(files.said(&root, stale).await, "conflict docs/a.md");
    let next = write("docs/a.md", "two", Some(&made));
    let next = hash(files.call(&root, next).await.unwrap());
    assert_eq!(hash(files.call(&root, read).await.unwrap()), next);
    let read = |at: &str| FilesOp::Read { path: path(at) };
    assert_eq!(files.said(&root, read("docs")).await, "not-a-file docs");
    assert_eq!(files.said(&root, read("gone.md")).await, "missing gone.md");
}

#[tokio::test]
async fn two_writes_from_one_version_one_wins_the_other_is_a_conflict() {
    let root = Folder::new();
    let files = Files::start();
    let base = hash(
        files
            .call(&root, write("a.txt", "base", None))
            .await
            .unwrap(),
    );
    let left = files.said(&root, write("a.txt", "left", Some(&base))).await;
    let right = files
        .said(&root, write("a.txt", "right", Some(&base)))
        .await;
    assert_eq!((left.as_str(), right.as_str()), ("ok", "conflict a.txt"));
    assert_eq!(root.text("a.txt"), "left");
}

#[tokio::test]
async fn bytes_are_written_as_they_are_with_the_hash_a_read_gives() {
    let root = Folder::new();
    let files = Files::start();
    let bytes: Vec<u8> = (0..=255_u8).chain([0xff, 0xfe, 0, 0x80]).collect();
    let made = files
        .call(&root, write_bytes("in/a.bin", &bytes, None))
        .await;
    let FilesDone::Written(made) = made.unwrap() else {
        panic!("not a write");
    };
    assert_eq!(std::fs::read(root.at("in/a.bin")).unwrap(), bytes);
    assert_eq!(made.size.get(), 260);
    let read = FilesOp::Read {
        path: path("in/a.bin"),
    };
    let FilesDone::Read(read) = files.call(&root, read).await.unwrap() else {
        panic!("not a read");
    };
    assert_eq!(
        (read.hash.as_str(), read.binary),
        (made.hash.as_str(), true)
    );
    let stale = write_bytes("in/a.bin", b"x", None);
    assert_eq!(files.said(&root, stale).await, "conflict in/a.bin");
    let next = write_bytes("in/a.bin", b"", Some(&made.hash));
    assert_eq!(files.said(&root, next).await, "ok");
    assert_eq!(std::fs::read(root.at("in/a.bin")).unwrap(), b"");
}
