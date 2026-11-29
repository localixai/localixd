//! A write held past its deadline (a fake whose work waits until the test lets it end): its
//! request is answered failed, but its file stays held until the work really ends, and a write of
//! another file is not held by it. Whether a hold is granted is read without any wait: the task
//! takes its orders one after another, so once a later hold of another file is granted, the task
//! has decided the earlier one.

use std::pin::pin;
use std::time::Duration;

use futures::poll;
use localixd_core::FilesFailure;

use super::Files;
use crate::files::held_change;

/// Past this the held write is answered.
const SHORT: Duration = Duration::from_millis(50);

fn file(path: &str) -> (String, String) {
    ("/work".to_owned(), path.to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_past_its_deadline_holds_its_file_until_it_really_ends() {
    let files = Files::start();
    let (release, released) = std::sync::mpsc::sync_channel::<()>(0);
    let first = held_change(&files.0, file("a.txt"), SHORT, move || {
        released.recv().unwrap();
        Ok(())
    })
    .await;
    assert!(matches!(first, Err(FilesFailure::Failed(_))), "{first:?}");

    // The next write of that file asks, and is not let run while the first still does.
    let (root, path) = file("a.txt");
    let mut next = pin!(files.0.hold(root, path));
    assert!(poll!(&mut next).is_pending());
    let (root, path) = file("b.txt");
    let other = files.0.hold(root, path).await;
    assert!(other.is_some(), "another file is not held by it");
    assert!(
        poll!(&mut next).is_pending(),
        "two writes of one file ran at once"
    );

    // The first's work ends: the next is let run.
    tokio::task::spawn_blocking(move || release.send(()).unwrap())
        .await
        .unwrap();
    assert!(next.await.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn writes_of_one_file_run_in_the_order_asked() {
    let files = Files::start();
    let (root, path) = file("a.txt");
    let first = files.0.hold(root.clone(), path.clone()).await;
    let mut second = pin!(files.0.hold(root.clone(), path.clone()));
    assert!(poll!(&mut second).is_pending());
    let mut third = pin!(files.0.hold(root, path));
    assert!(poll!(&mut third).is_pending());
    drop(first);
    let second = second.await;
    assert!(second.is_some());
    let (root, path) = file("b.txt");
    drop(files.0.hold(root, path).await);
    assert!(
        poll!(&mut third).is_pending(),
        "the third ran beside the second"
    );
    drop(second);
    assert!(third.await.is_some());
}
