//! Entries made, moved and deleted through the shell. A folder is made with the folders above
//! it, one already there is refused, and never through a link out of the root. An entry is
//! renamed or moved inside the root, never over something there; only its case changes on a
//! system that ignores case too; a link moves as a link, and nothing moves out of the root or in
//! from outside. A file is deleted, a full folder only when recursive; a link is deleted, never
//! what it points to, even inside a folder deleted whole; nothing outside the root is deleted
//! through a link to a folder.

use localixd_core::FilesOp;

use super::{Files, Folder, path};

fn mkdir(at: &str) -> FilesOp {
    FilesOp::Mkdir { path: path(at) }
}

fn rename(from: &str, to: &str) -> FilesOp {
    FilesOp::Rename {
        from: path(from),
        to: path(to),
    }
}

fn delete(at: &str, recursive: bool) -> FilesOp {
    FilesOp::Delete {
        path: path(at),
        recursive,
    }
}

/// The folder with a file of its own outside the root, which nothing may touch.
fn outside() -> Folder {
    let outside = Folder::new();
    outside.write("secret", "keep me");
    outside
}

#[tokio::test]
async fn with_the_folders_above_it_one_already_there_is_refused() {
    let root = Folder::new();
    let files = Files::start();
    assert_eq!(files.said(&root, mkdir("a/b/c")).await, "ok");
    assert!(root.at("a/b/c").is_dir());
    assert_eq!(files.said(&root, mkdir("a/b")).await, "exists a/b");
    root.write("file", "");
    assert_eq!(files.said(&root, mkdir("file")).await, "exists file");
    let under = files.said(&root, mkdir("file/under")).await;
    assert_eq!(under, "not-a-folder file/under");
}

#[tokio::test]
async fn never_through_a_link_out_of_the_root() {
    let (root, outside) = (Folder::new(), outside());
    root.link("out", &outside.path);
    let files = Files::start();
    assert_eq!(
        files.said(&root, mkdir("out/made")).await,
        "outside out/made"
    );
    assert!(!outside.at("made").exists());
}

#[tokio::test]
async fn inside_the_root_never_over_something_there() {
    let root = Folder::new();
    root.write("a.txt", "a");
    root.write("b.txt", "b");
    std::fs::create_dir(root.at("dir")).unwrap();
    let files = Files::start();
    assert_eq!(files.said(&root, rename("a.txt", "dir/a.txt")).await, "ok");
    assert_eq!(root.text("dir/a.txt"), "a");
    let over = files.said(&root, rename("b.txt", "dir/a.txt")).await;
    assert_eq!(over, "exists dir/a.txt");
    let gone = files.said(&root, rename("gone.txt", "x.txt")).await;
    assert_eq!(gone, "missing gone.txt");
    let nowhere = files.said(&root, rename("b.txt", "nowhere/b.txt")).await;
    assert_eq!(nowhere, "missing nowhere");
    let into = files.said(&root, rename("dir", "dir/inner")).await;
    assert_eq!(into, "outside dir/inner");
    let onto = files.said(&root, rename("dir", "b.txt/inner")).await;
    assert_eq!(onto, "not-a-folder b.txt");
}

#[tokio::test]
async fn only_its_case_changed_on_a_system_that_ignores_case_too() {
    let root = Folder::new();
    root.write("readme.md", "r");
    let files = Files::start();
    assert_eq!(
        files.said(&root, rename("readme.md", "README.md")).await,
        "ok"
    );
    assert_eq!(root.text("README.md"), "r");
}

#[tokio::test]
async fn a_link_moves_as_a_link_nothing_moves_out_of_the_root_or_in_from_outside() {
    let (root, outside) = (Folder::new(), outside());
    root.link("out", &outside.path);
    root.link("leak", &outside.at("secret"));
    let files = Files::start();
    assert_eq!(files.said(&root, rename("leak", "leak2")).await, "ok");
    let moved = std::fs::symlink_metadata(root.at("leak2")).unwrap();
    assert!(moved.file_type().is_symlink());
    assert_eq!(outside.text("secret"), "keep me");
    root.write("mine.txt", "m");
    let out = files.said(&root, rename("mine.txt", "out/mine.txt")).await;
    assert_eq!(out, "outside out");
    let stolen = files.said(&root, rename("out/secret", "stolen")).await;
    assert_eq!(stolen, "outside out");
    assert!(!outside.at("mine.txt").exists());
}

#[tokio::test]
async fn a_file_a_full_folder_only_when_recursive() {
    let root = Folder::new();
    root.write("dir/inner/x", "x");
    root.write("file", "f");
    let files = Files::start();
    assert_eq!(files.said(&root, delete("file", false)).await, "ok");
    assert!(!root.at("file").exists());
    assert_eq!(
        files.said(&root, delete("dir", false)).await,
        "not-empty dir"
    );
    std::fs::create_dir(root.at("empty")).unwrap();
    assert_eq!(files.said(&root, delete("empty", false)).await, "ok");
    assert_eq!(files.said(&root, delete("dir", true)).await, "ok");
    assert!(!root.at("dir").exists());
    assert_eq!(
        files.said(&root, delete("gone", false)).await,
        "missing gone"
    );
}

#[tokio::test]
async fn a_link_never_what_it_points_to_even_inside_a_folder_deleted_whole() {
    let (root, outside) = (Folder::new(), outside());
    root.link("out", &outside.path);
    std::fs::create_dir(root.at("dir")).unwrap();
    root.link("dir/out", &outside.path);
    let files = Files::start();
    assert_eq!(files.said(&root, delete("out", true)).await, "ok");
    assert_eq!(files.said(&root, delete("dir", true)).await, "ok");
    assert!(std::fs::symlink_metadata(root.at("out")).is_err());
    assert_eq!(outside.text("secret"), "keep me");
}

#[tokio::test]
async fn nothing_outside_the_root_through_a_link_to_a_folder() {
    let (root, outside) = (Folder::new(), outside());
    root.link("out", &outside.path);
    let files = Files::start();
    assert_eq!(
        files.said(&root, delete("out/secret", false)).await,
        "outside out"
    );
    assert!(outside.at("secret").exists());
}
