//! The hub: every folder on one machine watcher. A folder under another one watched is covered by
//! it and handed to the machine when that one goes; one folder may be watched by several
//! listeners; nothing is lost silently when the router falls behind (S6).

use std::path::{Path, PathBuf};
use std::time::Duration;

use localixd_fs::watch::{Hub, Watch, Watched};
use tokio::sync::mpsc::{Receiver, channel};

use super::Folder;

/// One listener of one folder on `hub`.
struct Listening {
    watch: Watch,
    seen: Receiver<Watched<u8>>,
}

async fn listen(hub: &Hub, root: &Path, capacity: usize) -> Listening {
    let (sink, seen) = channel(capacity);
    let (hub, root) = (hub.clone(), root.to_path_buf());
    let watch = tokio::task::spawn_blocking(move || hub.open(&root, 0, sink))
        .await
        .unwrap()
        .unwrap();
    Listening { watch, seen }
}

/// Writes `file` until `listening` has said it (the machine's stream starts a moment after it is
/// given a folder), then forgets what it said.
async fn hears(listening: &mut Listening, root: &Folder, file: &str) -> bool {
    let wanted = root.at(file);
    for turn in 0..30 {
        root.write(file, &turn.to_string());
        let said = tokio::time::timeout(Duration::from_millis(300), async {
            while let Some(watched) = listening.seen.recv().await {
                if matches!(&watched, Watched::Seen { path: Some(path), .. } if *path == wanted) {
                    return true;
                }
            }
            false
        })
        .await;
        if said == Ok(true) {
            while listening.seen.try_recv().is_ok() {}
            return true;
        }
    }
    false
}

#[tokio::test]
async fn a_folder_under_one_watched_is_heard_and_heard_on_once_that_one_closes() {
    let root = Folder::new();
    std::fs::create_dir(root.at("inner")).unwrap();
    let hub = Hub::start();
    let mut outer = listen(&hub, &root.path, 64).await;
    let mut inner = listen(&hub, &root.at("inner"), 64).await;
    assert!(
        hears(&mut outer, &root, "inner/a").await,
        "the outer never heard"
    );
    assert!(
        hears(&mut inner, &root, "inner/b").await,
        "the covered folder never heard"
    );
    outer.watch.close();
    assert!(
        hears(&mut inner, &root, "inner/c").await,
        "the inner folder was not handed to the machine when the outer closed"
    );
    inner.watch.close();
}

#[tokio::test]
async fn an_outer_folder_opened_after_an_inner_one_takes_it_over() {
    let root = Folder::new();
    std::fs::create_dir(root.at("inner")).unwrap();
    let hub = Hub::start();
    let mut inner = listen(&hub, &root.at("inner"), 64).await;
    assert!(hears(&mut inner, &root, "inner/a").await);
    let mut outer = listen(&hub, &root.path, 64).await;
    assert!(hears(&mut outer, &root, "b").await, "the outer never heard");
    assert!(
        hears(&mut inner, &root, "inner/c").await,
        "the inner went quiet"
    );
    inner.watch.close();
    assert!(
        hears(&mut outer, &root, "inner/d").await,
        "the outer lost the inner's tree"
    );
    outer.watch.close();
}

#[tokio::test]
async fn one_folder_has_as_many_listeners_as_open_it() {
    let root = Folder::new();
    let hub = Hub::start();
    let mut first = listen(&hub, &root.path, 64).await;
    let mut second = listen(&hub, &root.path, 64).await;
    assert!(hears(&mut first, &root, "a").await);
    assert!(hears(&mut second, &root, "b").await);
    first.watch.close();
    assert!(
        hears(&mut second, &root, "c").await,
        "closing one closed both"
    );
    second.watch.close();
}

#[tokio::test]
async fn a_folder_that_is_not_there_is_refused_also_under_one_watched() {
    let root = Folder::new();
    let hub = Hub::start();
    let outer = listen(&hub, &root.path, 64).await;
    for missing in [root.at("gone"), PathBuf::from("/no/such/folder/anywhere")] {
        let (sink, _seen) = channel::<Watched<u8>>(1);
        let hub = hub.clone();
        let opened = tokio::task::spawn_blocking(move || hub.open(&missing, 0, sink))
            .await
            .unwrap();
        assert!(opened.is_err(), "a folder that is not there was watched");
    }
    outer.watch.close();
}

#[tokio::test]
async fn the_hub_watches_again_after_everything_was_closed() {
    let root = Folder::new();
    let hub = Hub::start();
    let mut first = listen(&hub, &root.path, 64).await;
    assert!(hears(&mut first, &root, "a").await);
    first.watch.close();
    let mut again = listen(&hub, &root.path, 64).await;
    assert!(
        hears(&mut again, &root, "b").await,
        "no watch after the hub went idle"
    );
    again.watch.close();
}

#[tokio::test]
async fn events_dropped_while_the_router_is_behind_are_said_as_everything() {
    let root = Folder::new();
    let hub = Hub::start();
    // A mailbox of one, not read: the router waits on it, and the machine's events pile up.
    let mut listening = listen(&hub, &root.path, 1).await;
    assert!(hears(&mut listening, &root, "ready").await);
    for n in 0..4000 {
        root.write(&format!("f{n}"), "x");
    }
    let said_everything = tokio::time::timeout(Duration::from_secs(30), async {
        while let Some(watched) = listening.seen.recv().await {
            if matches!(watched, Watched::Seen { path: None, .. }) {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(said_everything, Ok(true), "lost events were never said");
    listening.watch.close();
}
