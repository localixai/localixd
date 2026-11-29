//! An install folder followed (`WatchCall::FollowInstall`): a change there reaches the shell as
//! `WatchEvent::Install` naming the folder as it was followed; once let go, nothing more.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a failed assertion is the test's failure"
)]

use std::time::Duration;

use localixd_core::{Input, WatchCall, WatchEvent};
use tokio::sync::mpsc;

use super::WatchLink;
use crate::shell::Mail;

/// How many writes a case makes before it fails, and how long it waits on each: the machine's
/// watch arms a moment after it is asked, and a change before it is not heard.
const TRIES: u32 = 10;
const HEARD_WITHIN: Duration = Duration::from_secs(1);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_in_an_install_folder_is_told_by_the_folder_followed() {
    let folder = tempfile::tempdir().unwrap();
    let place = folder.path().to_string_lossy().into_owned();
    let (mailbox, mut mail) = mpsc::channel(16);
    let link = WatchLink::start(mailbox);
    link.call(WatchCall::FollowInstall {
        place: place.clone(),
    })
    .await;
    let mut heard = None;
    for tried in 0..TRIES {
        std::fs::write(folder.path().join(format!("agent-{tried}")), "x").unwrap();
        if let Ok(Some(Mail::Input(input))) = tokio::time::timeout(HEARD_WITHIN, mail.recv()).await
        {
            heard = Some(input);
            break;
        }
    }
    let Some(Input::Watch(WatchEvent::Install { place: told })) = heard else {
        panic!("no install change heard: {heard:?}");
    };
    assert_eq!(told, place);
    link.call(WatchCall::UnfollowInstall { place }).await;
}
