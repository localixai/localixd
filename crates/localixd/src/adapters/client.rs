//! A client's connection task, and what the client's input ending means for it (ACP's stdio
//! transport, "Shutdown": the client closes the agent's input to end the connection, and the agent
//! exits once it has finished or stopped its work; D3: no request is dropped unanswered).
//! `localixd-acp` answers every request read before the end; once only turns wait it says so, and
//! here that decides: the connection that ends the daemon (`acp --embedded`'s stdio) shuts it
//! down, which stops its harnesses, so a turn in flight fails as its harness ends (D6) and that is
//! answered too; any other connection closes, and its turns go on in the daemon for whoever
//! watches (D6).

use std::time::Duration;

use localixd_acp::{Lines, Outbox, ToClient};
use localixd_core::{ConnId, Input, Level, Log};
use localixd_transport::Lines as LinePair;
use tokio::sync::oneshot;
use tokio::task::JoinSet;

use super::{Mailbox, ToCore};
use crate::log::Logger;
use crate::shell::Mail;

/// How long the daemon, once it has ended, waits for its clients to be written what was sent to
/// them before it exits: a client that stopped reading cannot hold it (S6).
pub(super) const FLUSH_WITHIN: Duration = Duration::from_secs(5);

/// One client connection to serve.
pub(super) struct Serving {
    pub(super) lines: LinePair,
    pub(super) deliver: ToCore<ConnId>,
    pub(super) outbox: Outbox<ToClient>,
    pub(super) inbox: localixd_acp::Inbox<ToClient>,
    /// Whether the daemon ends with it.
    pub(super) ends_daemon: bool,
    pub(super) log: Logger,
}

/// Serves `serving` until it ends; the daemon is told to shut down once, when the connection that
/// ends it has nothing left but turns, or has ended.
pub(super) async fn serve(serving: Serving) {
    let Serving {
        lines: (sink, stream),
        deliver,
        outbox,
        inbox,
        ends_daemon,
        log,
    } = serving;
    let mailbox = deliver.mailbox.clone();
    let closer = outbox.clone();
    let (quiet, quieted) = oneshot::channel();
    let served =
        localixd_acp::serve_client(Lines::new(sink, stream), deliver, outbox, inbox, quiet);
    tokio::pin!(served);
    let mut shut_down = false;
    let outcome = tokio::select! {
        outcome = &mut served => outcome,
        Ok(()) = quieted => {
            if ends_daemon {
                shut_down = true;
                shut_down_daemon(&mailbox).await;
            } else {
                // A connection that ended already has nothing left to close.
                let _gone = closer.close().await;
            }
            served.await
        }
    };
    if let Err(error) = outcome {
        log.write(&Log::new(Level::Warn, "client.connection_failed").with("error", error));
    }
    if ends_daemon && !shut_down {
        shut_down_daemon(&mailbox).await;
    }
}

/// The daemon ends (the core stops every harness, then exits); a shell gone has ended already.
async fn shut_down_daemon(mailbox: &Mailbox) {
    drop(mailbox.send(Mail::Input(Input::Shutdown)).await);
}

/// Closes every client once what was sent to it is out, and waits for each to be written, at most
/// [`FLUSH_WITHIN`].
pub(super) async fn flush<'a>(
    clients: impl Iterator<Item = &'a Outbox<ToClient>>,
    connections: &mut JoinSet<()>,
) {
    // Inside the bound: closing waits while a connection's outbox is full.
    let written = tokio::time::timeout(FLUSH_WITHIN, async {
        for outbox in clients {
            // A connection that ended already has nothing left to write.
            let _gone = outbox.close().await;
        }
        while connections.join_next().await.is_some() {}
    });
    if written.await.is_err() {
        connections.abort_all();
    }
}
