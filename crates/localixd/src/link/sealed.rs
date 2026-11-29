//! A served stream: every frame from the browser is opened and becomes one ACP message for the
//! core, and every message the core writes is sealed and sent as one binary frame, so the relay
//! carries bytes it cannot read, change, drop, repeat or reorder unseen. The stream reaches the
//! shell as a client connection of its device, like any other ([`Accepted`]). Two tasks, one each
//! way, so a slow core never stops the browser's frames being read, nor a slow browser the core's
//! being sealed; each way is one channel, so frames leave in the order they were written and nonces
//! are taken in that order.
//!
//! How it closes: a frame that does not open, `4400 e2e_failed`; the device revoked (the core
//! closed its connection after `access.toml` changed, and the adapters said why first),
//! `4403 revoked`; the keeper closing the link, `1000`. Nothing a frame holds is ever logged.

use std::io;

use futures::{Sink, Stream};
use localixd_core::{Level, Log};
use localixd_e2e::wire::Close;
use localixd_e2e::{Opener, Sealer};
use localixd_transport::{StreamFrames, StreamSender};
use tokio::sync::{mpsc, oneshot};

use super::stream::{Held, Order, Served};
use crate::access_log::AccessEvent;
use crate::adapters::{Accepted, Mailbox};
use crate::log::Logger;
use crate::shell::Mail;

/// How many messages wait each way before their sender waits (S6).
const LINES: usize = 64;

/// Where a served stream goes.
pub(super) struct To {
    /// The shell's mailbox.
    pub mailbox: Mailbox,
    /// The log.
    pub log: Logger,
}

/// Serves the stream until either end closes it.
pub(super) async fn serve(
    mut sender: StreamSender,
    frames: StreamFrames,
    held: Held,
    served: Served,
    orders: mpsc::Receiver<Order>,
    to: To,
) {
    let (sealer, opener) = served.channel.split();
    let (to_core, from_browser) = mpsc::channel::<io::Result<String>>(LINES);
    let (to_browser, from_core) = mpsc::channel::<String>(LINES);
    let (revoke, revoked) = oneshot::channel();
    let device = served.grant.device.to_string();
    let accepted = Accepted {
        lines: (Box::pin(sink(to_browser)), Box::pin(stream(from_browser))),
        grant: served.grant,
        ends_daemon: false,
        revoke: Some(revoke),
        listener: false,
    };
    if to.mailbox.send(Mail::Open(accepted)).await.is_err() {
        return;
    }
    // An open's first handshake message carried the browser's first ACP message.
    if let Some(first) = served.first {
        let Ok(text) = String::from_utf8(first) else {
            return close(&mut sender, Close::Failed, &to.log).await;
        };
        if to_core.send(Ok(text)).await.is_err() {
            return;
        }
    }
    let (failed, failure) = oneshot::channel();
    let reader = tokio::spawn(read(frames, held, opener, to_core, failed));
    let ways = Ways {
        sealer,
        from_core,
        revoked,
        device,
        failure,
        orders,
    };
    write(&mut sender, ways, &to.log).await;
    reader.abort();
}

/// The browser's frames opened, in order, to the core; a frame that does not open (or is not
/// UTF-8) says so on `failed` and ends this way. The browser leaving ends it too, and the core
/// then hears the connection close.
async fn read(
    mut frames: StreamFrames,
    mut held: Held,
    mut opener: Opener,
    to_core: mpsc::Sender<io::Result<String>>,
    failed: oneshot::Sender<()>,
) {
    loop {
        let frame = match held.pop() {
            Some(frame) => frame,
            None => match frames.next().await {
                Some(frame) => frame,
                None => return,
            },
        };
        let text = opener
            .open(frame)
            .ok()
            .and_then(|body| String::from_utf8(body.into_vec()).ok());
        let Some(text) = text else {
            let _gone = failed.send(());
            return;
        };
        if to_core.send(Ok(text)).await.is_err() {
            return;
        }
    }
}

/// What the writing way listens to.
struct Ways {
    sealer: Sealer,
    from_core: mpsc::Receiver<String>,
    revoked: oneshot::Receiver<()>,
    /// The device the stream is, for `access.log` when it is revoked.
    device: String,
    failure: oneshot::Receiver<()>,
    orders: mpsc::Receiver<Order>,
}

/// The core's messages sealed, in order, to the browser, until something ends the stream.
async fn write(sender: &mut StreamSender, mut ways: Ways, log: &Logger) {
    loop {
        tokio::select! {
            line = ways.from_core.recv() => {
                let Some(text) = line else {
                    // The core let the connection go: revoked if the adapters said so first.
                    if ways.revoked.try_recv().is_ok() {
                        log.access(&AccessEvent::Revoked {
                            device: ways.device,
                            reason: "link stream closed".to_owned(),
                        });
                        return close(sender, Close::Revoked, log).await;
                    }
                    return sender.close(1000, "").await;
                };
                let Ok(frame) = ways.sealer.seal(text.as_bytes()) else {
                    return close(sender, Close::Failed, log).await;
                };
                if sender.send(frame).await.is_err() {
                    return;
                }
            }
            failed = &mut ways.failure => {
                // `Ok`: a frame did not open. `Err`: the reading way ended, the browser gone.
                if failed.is_ok() {
                    close(sender, Close::Failed, log).await;
                }
                return;
            }
            order = ways.orders.recv() => match order {
                Some(Order::Adopt) => {}
                Some(Order::Close) | None => return sender.close(1000, "").await,
            },
        }
    }
}

async fn close(sender: &mut StreamSender, close: Close, log: &Logger) {
    let said = Log::new(Level::Info, "link.stream_closed")
        .with("code", close.code())
        .with("reason", close.reason());
    log.write(&said);
    sender.close(close.code(), close.reason()).await;
}

/// The core's side of the outgoing way: each message the connection writes.
fn sink(to_browser: mpsc::Sender<String>) -> impl Sink<String, Error = io::Error> + Send {
    futures::sink::unfold(to_browser, |to_browser, line: String| async move {
        to_browser
            .send(line)
            .await
            .map_err(|_gone| io::Error::new(io::ErrorKind::BrokenPipe, "the stream closed"))?;
        Ok::<_, io::Error>(to_browser)
    })
}

/// The core's side of the incoming way: each opened message, ending when the browser leaves.
fn stream(
    mut from_browser: mpsc::Receiver<io::Result<String>>,
) -> impl Stream<Item = io::Result<String>> + Send {
    futures::stream::poll_fn(move |context| from_browser.poll_recv(context))
}
