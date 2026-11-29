//! Session files followed on the machine: an append is read as whole lines, a partial line waits
//! for its end; a file renamed over is a new file under the same name; a cut file is shorter, and
//! its old end has no anchor; a rewrite of the same size keeps the size and changes the anchor; a
//! deleted file is named, and then reads as none; a file in a folder made after the watch began
//! is named by its path; a line longer than the read is passed over once it ends; a burst of
//! 10 000 lines is said in several flushes, and every byte read once.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use localixd_fs::session::stat;

use super::Folder;
use super::shell::{Shell, anchor, tail};

/// A fresh root with its names watched, the watch up: a write made before the system's stream
/// started is never said, so `ready` is written again until it is.
async fn watched() -> (Shell, Folder) {
    let root = Folder::new();
    std::fs::create_dir_all(root.at("p")).unwrap();
    let mut shell = Shell::new();
    shell.watch_names(&root.path).await;
    for _ in 0..30 {
        root.write("ready", "again");
        if shell
            .until(Duration::from_millis(300), |shell| shell.said_name("ready"))
            .await
        {
            shell.names.clear();
            return (shell, root);
        }
    }
    panic!("the watch never came up");
}

fn append(path: &Path, text: &str) {
    let mut file = OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

async fn named(shell: &mut Shell, name: &str) {
    let said = shell
        .until(Duration::from_secs(10), |shell| shell.said_name(name))
        .await;
    assert!(said, "{name} never named: {:?}", shell.names);
}

#[tokio::test]
async fn an_append_is_read_as_whole_lines_a_partial_line_waits_for_its_end() {
    let (mut shell, root) = watched().await;
    let path = root.write("p/a.jsonl", "one\n");
    append(&path, "two\nthr");
    named(&mut shell, "p/a.jsonl").await;
    let (first, _) = tail(&path, 0, 1024).unwrap();
    assert_eq!(
        (first.lines, first.next, first.skipped),
        (vec!["one".into(), "two".into()], 8, 0)
    );
    assert_eq!(tail(&path, 8, 1024).unwrap().0.next, 8);
    append(&path, "ee\n");
    let (rest, _) = tail(&path, 8, 1024).unwrap();
    assert_eq!((rest.lines, rest.next), (vec!["three".into()], 14));
}

#[tokio::test]
async fn a_file_renamed_over_is_a_new_file_under_the_same_name() {
    let (mut shell, root) = watched().await;
    let path = root.write("p/a.jsonl", "old\n");
    let before = stat(&path).unwrap().unwrap();
    let fresh = root.write("p/.a.tmp", "new\n");
    std::fs::rename(fresh, &path).unwrap();
    named(&mut shell, "p/a.jsonl").await;
    let after = stat(&path).unwrap().unwrap();
    assert_ne!(after.ino, before.ino);
    let (read, file) = tail(&path, 0, 1024).unwrap();
    assert_eq!(file.ino, after.ino);
    assert_eq!(read.lines, ["new"]);
}

#[tokio::test]
async fn a_cut_file_is_shorter_and_its_old_end_has_no_anchor() {
    let (mut shell, root) = watched().await;
    let path = root.write("p/a.jsonl", "one\ntwo\n");
    let end = stat(&path).unwrap().unwrap().size;
    assert!(anchor(&path, end).is_some());
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(4)
        .unwrap();
    named(&mut shell, "p/a.jsonl").await;
    assert_eq!(stat(&path).unwrap().unwrap().size, 4);
    assert_eq!(anchor(&path, end), None);
}

#[tokio::test]
async fn a_rewrite_of_the_same_size_keeps_the_size_and_changes_the_anchor() {
    let (_shell, root) = watched().await;
    let path = root.write("p/a.jsonl", "aaaa\n");
    let before = anchor(&path, 5).unwrap();
    root.write("p/a.jsonl", "bbbb\n");
    assert_eq!(stat(&path).unwrap().unwrap().size, 5);
    assert_ne!(anchor(&path, 5).unwrap(), before);
}

#[tokio::test]
async fn a_deleted_file_is_named_and_then_reads_as_none() {
    let (mut shell, root) = watched().await;
    let path = root.write("p/a.jsonl", "one\n");
    std::fs::remove_file(&path).unwrap();
    named(&mut shell, "p/a.jsonl").await;
    assert_eq!(stat(&path).unwrap(), None);
    assert!(tail(&path, 0, 1024).is_none());
    assert_eq!(anchor(&path, 0), None);
}

#[tokio::test]
async fn a_file_in_a_folder_made_after_the_watch_began_is_named_by_its_path() {
    let (mut shell, root) = watched().await;
    root.write("fresh/deep/s.jsonl", "one\n");
    named(&mut shell, "fresh/deep/s.jsonl").await;
}

#[tokio::test]
async fn a_line_longer_than_the_read_is_passed_over_once_it_ends() {
    let root = Folder::new();
    let path = root.write("p/a.jsonl", &"x".repeat(300));
    let (long, _) = tail(&path, 0, 100).unwrap();
    assert_eq!((long.lines.len(), long.next), (0, 0));
    append(&path, "\nshort\n");
    let (passed, _) = tail(&path, 0, 100).unwrap();
    assert_eq!((passed.next, passed.skipped), (301, 301));
    assert_eq!(tail(&path, 301, 100).unwrap().0.lines, ["short"]);
}

#[tokio::test]
async fn a_burst_of_10_000_lines_is_said_in_several_flushes_and_every_byte_read_once() {
    let (mut shell, root) = watched().await;
    let path = root.at("p/burst.jsonl");
    let (mut read, mut written, mut next) = (Vec::new(), Vec::new(), 0_u64);
    let mut heard = 0;
    // Every flush that names the file reads on from where the last read ended, in order.
    let follow = |shell: &Shell, heard: &mut usize, read: &mut Vec<String>, next: &mut u64| {
        let fresh = shell.names[*heard..].iter().flatten().flatten();
        let named = fresh.filter(|name| *name == "p/burst.jsonl").count();
        *heard = shell.names.len();
        for _ in 0..named {
            while let Some((one, _)) = tail(&path, *next, 16 * 1024) {
                if one.next == *next {
                    break;
                }
                read.extend(one.lines);
                *next = one.next;
            }
        }
    };
    for chunk in 0..25 {
        let lines: Vec<String> = (0..400)
            .map(|i| format!("{{\"n\":{}}}", chunk * 400 + i))
            .collect();
        append(&path, &format!("{}\n", lines.join("\n")));
        written.extend(lines);
        shell.until(Duration::from_millis(60), |_| false).await;
        follow(&shell, &mut heard, &mut read, &mut next);
    }
    let size = stat(&path).unwrap().unwrap().size;
    for _ in 0..100 {
        if next == size {
            break;
        }
        shell.until(Duration::from_millis(100), |_| false).await;
        follow(&shell, &mut heard, &mut read, &mut next);
    }
    assert_eq!(read, written);
    let flushes = shell
        .names
        .iter()
        .flatten()
        .filter(|names| names.iter().any(|n| n == "p/burst.jsonl"));
    assert!(flushes.count() > 1);
}
