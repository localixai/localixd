//! What `link` and `unlink` learn of a running daemon: whether one answers on the folder's
//! socket, and what its `link.status.json` says, waited for by the folder's watch (an event,
//! never a poll) up to one known deadline (E5).

use std::path::Path;
use std::time::Duration;

use localixd_fs::watch::{Hub, Watched};
use localixd_link::status::{LinkStatus, State};
use localixd_transport::Socket;
use tokio::sync::mpsc;

use crate::link::files;

/// How long a daemon may take to answer on its socket before it counts as not running.
const ANSWER_WITHIN: Duration = Duration::from_millis(300);

/// Whether a daemon answers on the folder's socket now.
pub(super) async fn answers(home: &Path) -> bool {
    let socket = home.join("daemon.sock");
    let connect = Socket::connect(&socket, 1024);
    matches!(
        tokio::time::timeout(ANSWER_WITHIN, connect).await,
        Ok(Ok(_))
    )
}

/// What the running daemon's status file says now; anything unreadable is no status.
pub(super) fn read_status(home: &Path) -> Option<LinkStatus> {
    let text = std::fs::read_to_string(home.join(files::LINK_STATUS)).ok()?;
    LinkStatus::parse(&text)
}

/// Whether the running daemon says the link to `url` is up, within `within`: read now, then
/// again at each change in the folder, until it does or the deadline passes.
pub(super) async fn link_up(home: &Path, url: &str, within: Duration) -> bool {
    let up = |home: &Path| {
        read_status(home)
            .is_some_and(|status| status.url.as_deref() == Some(url) && status.state == State::Up)
    };
    if up(home) {
        return true;
    }
    let (sink, mut seen) = mpsc::channel(16);
    let folder = home.to_path_buf();
    let hub = Hub::start();
    let opened = tokio::task::spawn_blocking(move || hub.open(&folder, (), sink)).await;
    let Ok(Ok(watch)) = opened else {
        // No watch to wait on: the one look already taken is the answer.
        return false;
    };
    // Up while the watch was being opened: no event will say it again.
    if up(home) {
        watch.close();
        return true;
    }
    let waited = tokio::time::timeout(within, async {
        while let Some(report) = seen.recv().await {
            match report {
                Watched::Seen { .. } if up(home) => return true,
                Watched::Seen { .. } => {}
                Watched::Failed { .. } => return false,
            }
        }
        false
    })
    .await;
    watch.close();
    waited.unwrap_or(false)
}
