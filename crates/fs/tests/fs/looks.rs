//! What a folder holds when the watch cannot have seen it written: a folder moved into the root
//! whole (on both systems the move is one event for the folder, none for what it holds), and,
//! on Linux, a file written into a new folder after notify read that the folder was made but
//! before it added the folder's own watch.

use std::time::Duration;

use super::Folder;
use super::shell::Shell;

/// A root watched both ways (its folders and its names), the watch up.
async fn watched(root: &Folder) -> Shell {
    let mut shell = Shell::new();
    shell.watch(&root.path).await;
    shell.watch_names(&root.path).await;
    for _ in 0..30 {
        root.write("ready", "again");
        let up = shell
            .until(Duration::from_millis(300), |shell| {
                shell.said_name("ready") && shell.said_dir("")
            })
            .await;
        if up {
            shell.names.clear();
            shell.changes.clear();
            return shell;
        }
    }
    panic!("the watch never came up");
}

#[tokio::test]
async fn a_folder_moved_in_whole_is_named_by_what_it_holds() {
    let root = Folder::new();
    let outside = Folder::new();
    outside.write("moved/s.jsonl", "one\n");
    outside.write("moved/deep/t.jsonl", "two\n");
    let mut shell = watched(&root).await;
    std::fs::rename(outside.at("moved"), root.at("moved")).unwrap();
    let said = shell
        .until(Duration::from_secs(10), |shell| {
            shell.said_name("moved/s.jsonl")
                && shell.said_name("moved/deep/t.jsonl")
                && shell.said_dir("moved")
                && shell.said_dir("moved/deep")
        })
        .await;
    assert!(said, "names {:?}, changes {:?}", shell.names, shell.changes);
}

#[tokio::test]
async fn a_folder_renamed_inside_the_root_is_named_by_what_it_holds_under_its_new_name() {
    let root = Folder::new();
    root.write("old/s.jsonl", "one\n");
    let mut shell = watched(&root).await;
    std::fs::rename(root.at("old"), root.at("new")).unwrap();
    let said = shell
        .until(Duration::from_secs(10), |shell| {
            shell.said_name("new/s.jsonl")
        })
        .await;
    assert!(said, "names {:?}", shell.names);
}

/// Holds notify's thread inside its handler (the mailbox holds one report and nobody takes it)
/// with a folder's creation handled and its watch not yet added, writes into that folder then,
/// and lets everything go: the file is named only if the look waits for the watch. Linux only,
/// where watches are added folder by folder.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_file_written_in_a_new_folder_before_its_watch_is_added_is_named() {
    use localixd_fs::watch::{Hub, Watched};
    use tokio::sync::mpsc::{Receiver, channel};

    async fn holding(mailbox: &Receiver<Watched<u8>>) {
        for _ in 0..500 {
            if mailbox.len() == 1 {
                // The router goes on to its next report right after this one is in.
                tokio::time::sleep(Duration::from_millis(100)).await;
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the mailbox never filled");
    }

    let root = Folder::new();
    let (sink, mut mailbox) = channel(1);
    let (hub, path) = (Hub::start(), root.path.clone());
    let watch = tokio::task::spawn_blocking(move || hub.open(&path, 0_u8, sink))
        .await
        .unwrap()
        .unwrap();
    std::fs::create_dir(root.at("x")).unwrap();
    holding(&mailbox).await;
    // The router now waits to report `y`; `a` and `b` are read later, in one batch.
    std::fs::create_dir(root.at("y")).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    std::fs::create_dir(root.at("a")).unwrap();
    std::fs::create_dir(root.at("b")).unwrap();
    mailbox.recv().await.unwrap();
    holding(&mailbox).await;
    // `y` is in; taking it lets `a` in, and the router waits to report `b`: `a`'s creation is
    // handled, its look waits for its watch.
    mailbox.recv().await.unwrap();
    holding(&mailbox).await;
    root.write("a/f", "x");
    let wanted = Some(root.at("a/f"));
    let mut said = Vec::new();
    let named = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(Watched::Seen { path, .. }) = mailbox.recv().await {
            if path == wanted {
                return;
            }
            said.push(path);
        }
    })
    .await;
    assert!(named.is_ok(), "a/f never named: {said:?}");
    watch.close();
}
