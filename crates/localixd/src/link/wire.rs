//! The keeper's way out: the link's own socket and each stream are dialled, and the status file
//! is written, through a [`Wire`]. `serve`'s is [`Wss`]: the WSS transport ([`super::control`],
//! [`super::stream`]) and the daemon's folder. It is the keeper's one seam (V2): the keeper's
//! simulation runs the same keeper on tokio's paused clock over a wire of its own.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use super::stream::Order;
use super::{control, files, keeper, stream};

/// A status file being written: done, or why it could not be.
pub(super) type Written = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

/// What the keeper asks of the world outside it.
pub(super) trait Wire: Send {
    /// Starts one dial of the link's own socket on a task of its own, which tells the keeper
    /// what happens on it; aborting the handle gives the dial up, or drops the open link.
    fn control(&mut self, dialing: control::Dialing) -> AbortHandle;

    /// Starts one stream on a task of its own, which tells the keeper what happens on it and
    /// takes the keeper's orders from the sender given back.
    fn stream(&mut self, dialing: stream::Dialing) -> mpsc::Sender<Order>;

    /// Writes the status file whole, after every write asked before it.
    fn status(&mut self, path: PathBuf, text: String) -> Written;
}

/// The wire `serve` keeps the link on: WSS out, the status file on disk.
pub(super) struct Wss;

impl Wire for Wss {
    fn control(&mut self, dialing: control::Dialing) -> AbortHandle {
        control::spawn(dialing)
    }

    fn stream(&mut self, dialing: stream::Dialing) -> mpsc::Sender<Order> {
        stream::spawn(dialing)
    }

    fn status(&mut self, path: PathBuf, text: String) -> Written {
        Box::pin(keeper::blocking(move || files::write_status(&path, &text)))
    }
}
