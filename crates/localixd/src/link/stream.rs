//! One stream socket of the link: dialled at `<link>/<id>` or `<link>/spare` with the link's
//! credential; its frames held, bounded, until the link machine adopts it (a stream the service
//! asked for, once open; the spare, once its first frame is heard); then the browser's handshake
//! is answered (`localixd_e2e::respond`) and, once its key is a device let in here, the stream is
//! served sealed ([`super::sealed`]). Nothing a frame holds is ever logged.

use std::collections::VecDeque;
use std::sync::Arc;

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::link_e2e::PairingHello;
use localixd_core::{Level, Log};
use localixd_e2e::respond::{self, First};
use localixd_e2e::wire::Close;
use localixd_e2e::{FrameChannel, FrameOptions, KeyPair, Psk};
use localixd_link::{DialFailure, StreamEvent, StreamKey};
use localixd_transport::{
    CLIENT_MESSAGE_BYTES, DialError, DialTo, StreamFrames, StreamSender, dial_stream,
};
use tokio::sync::{mpsc, oneshot};

use super::{Ask, KeeperMail};
use crate::access_log::{AccessEvent, Via};
use crate::adapters::Mailbox;
use crate::devices::KeyRefusal;
use crate::log::Logger;

/// What the keeper says to a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    /// A client's stream from now on: answer its handshake.
    Adopt,
    /// Close it (1000), or give its dial up.
    Close,
}

/// One stream to dial.
pub(super) struct Dialing {
    /// The link it belongs to.
    pub generation: u64,
    /// The stream.
    pub key: StreamKey,
    /// Where.
    pub url: String,
    /// Whether it is the spare: its first frame is told, as that is what makes it a client's.
    pub spare: bool,
    /// The link's credential.
    pub token: Arc<str>,
    /// The daemon's identity.
    pub identity: Arc<KeyPair>,
    /// Where what happens is told and asked.
    pub keeper: mpsc::Sender<KeeperMail>,
    /// The shell's mailbox, where a served stream becomes a client connection.
    pub mailbox: Mailbox,
    /// The log.
    pub log: Logger,
}

/// A stream whose browser proved its key: the device's grant and the sealed channel.
pub(super) struct Served {
    /// What the device may do.
    pub grant: DeviceGrant,
    /// The keys both ways.
    pub channel: FrameChannel,
    /// The browser's first ACP message, carried in an open's first handshake message.
    pub first: Option<Vec<u8>>,
}

/// Frames heard before they could be taken, bounded at twice a message (S6).
#[derive(Debug, Default)]
pub(super) struct Held {
    frames: VecDeque<Vec<u8>>,
    bytes: usize,
}

impl Held {
    /// Holds one more; false once more than twice a message waits.
    fn push(&mut self, frame: Vec<u8>) -> bool {
        self.bytes = self.bytes.saturating_add(frame.len());
        self.frames.push_back(frame);
        self.bytes <= CLIENT_MESSAGE_BYTES.saturating_mul(2)
    }

    /// The oldest held frame.
    pub(super) fn pop(&mut self) -> Option<Vec<u8>> {
        let frame = self.frames.pop_front()?;
        self.bytes = self.bytes.saturating_sub(frame.len());
        Some(frame)
    }
}

/// Starts the stream's task; the sender gives it the keeper's orders.
pub(super) fn spawn(dialing: Dialing) -> mpsc::Sender<Order> {
    let (orders, heard) = mpsc::channel(4);
    tokio::spawn(run(dialing, heard));
    orders
}

async fn run(dialing: Dialing, mut orders: mpsc::Receiver<Order>) {
    let to = DialTo {
        url: &dialing.url,
        bearer: &dialing.token,
        headers: &[],
        most: CLIENT_MESSAGE_BYTES,
    };
    let dialled = tokio::select! {
        dialled = dial_stream(to) => dialled,
        // Given up (its dial took too long, or the link stopped): nothing was opened.
        _ = orders.recv() => return tell(&dialing, StreamEvent::Ended).await,
    };
    let socket = match dialled {
        Ok(socket) => socket,
        Err(error) => return tell(&dialing, StreamEvent::Failed(failure(error))).await,
    };
    tell(&dialing, StreamEvent::Opened).await;
    let (mut sender, mut frames) = socket.split();
    let mut held = Held::default();
    if hold(&dialing, &mut sender, &mut frames, &mut held, &mut orders).await {
        let answered = tokio::select! {
            served = handshake(&dialing, &mut sender, &mut frames, &mut held) => Some(served),
            // Closed by the keeper mid-handshake (the link stopped or was replaced).
            _ = orders.recv() => None,
        };
        match answered {
            Some(Some(served)) => {
                let to = super::sealed::To {
                    mailbox: dialing.mailbox.clone(),
                    log: dialing.log,
                };
                super::sealed::serve(sender, frames, held, served, orders, to).await;
            }
            Some(None) => {}
            None => sender.close(1000, "").await,
        }
    }
    tell(&dialing, StreamEvent::Ended).await;
}

/// Why a dial failed, as the link machine takes it.
fn failure(error: DialError) -> DialFailure {
    match error {
        DialError::Refused { status } => DialFailure::Status(status),
        DialError::Failed(said) => DialFailure::Said(said),
    }
}

async fn tell(dialing: &Dialing, event: StreamEvent) {
    let mail = KeeperMail::Stream {
        generation: dialing.generation,
        key: dialing.key,
        event,
    };
    drop(dialing.keeper.send(mail).await);
}

/// Holds frames until the stream is adopted; false when it ended or was closed first.
async fn hold(
    dialing: &Dialing,
    sender: &mut StreamSender,
    frames: &mut StreamFrames,
    held: &mut Held,
    orders: &mut mpsc::Receiver<Order>,
) -> bool {
    let mut told_first = false;
    loop {
        tokio::select! {
            order = orders.recv() => match order {
                Some(Order::Adopt) => return true,
                Some(Order::Close) | None => {
                    sender.close(1000, "").await;
                    return false;
                }
            },
            frame = frames.next() => {
                let Some(frame) = frame else { return false };
                if dialing.spare && !told_first {
                    told_first = true;
                    tell(dialing, StreamEvent::FirstFrame).await;
                }
                if !held.push(frame) {
                    sender.close(1008, "too much sent at once").await;
                    return false;
                }
            }
        }
    }
}

/// The next frame: a held one first, then the socket's.
async fn next(frames: &mut StreamFrames, held: &mut Held) -> Option<Vec<u8>> {
    match held.pop() {
        Some(frame) => Some(frame),
        None => frames.next().await,
    }
}

/// Asks the keeper; `None` once it is gone (the daemon is ending).
async fn ask<T>(dialing: &Dialing, make: impl FnOnce(oneshot::Sender<T>) -> Ask) -> Option<T> {
    let (reply, answer) = oneshot::channel();
    dialing
        .keeper
        .send(KeeperMail::Ask(make(reply)))
        .await
        .ok()?;
    answer.await.ok()
}

/// Answers the browser's handshake: its device and channel once it is let in,
/// or `None` once the stream is closed unserved (`4400` a frame that did not open, `4403` an
/// unknown or revoked key or no such invite, `4426` a first byte of another scheme).
async fn handshake(
    dialing: &Dialing,
    sender: &mut StreamSender,
    frames: &mut StreamFrames,
    held: &mut Held,
) -> Option<Served> {
    let frame = next(frames, held).await?;
    let refused = match respond::first(&dialing.identity, &frame) {
        Err(close) => close,
        Ok(First::Open(verdict)) => {
            let key = *verdict.key().as_bytes();
            match ask(dialing, |reply| Ask::Identify { key, reply }).await? {
                Err(KeyRefusal::UnknownKey) => Close::UnknownKey,
                Err(KeyRefusal::Revoked) => Close::Revoked,
                Ok(grant) => match verdict.admit(FrameOptions::default()) {
                    Ok(opened) => {
                        sender.send(opened.reply).await.ok()?;
                        return Some(served(dialing, grant, opened.channel, Some(opened.first)));
                    }
                    Err(close) => close,
                },
            }
        }
        Ok(First::Pair(invite)) => {
            let nameplate = invite.nameplate().to_string();
            match ask(dialing, |reply| Ask::Invite { nameplate, reply }).await? {
                None => Close::NoInvite,
                Some(held_invite) => {
                    let psk = Psk::from_bytes(held_invite.psk);
                    match invite.answer(&dialing.identity, &psk) {
                        Err(close) => close,
                        Ok((awaiting, second)) => {
                            sender.send(second).await.ok()?;
                            let third = next(frames, held).await?;
                            match pair(dialing, awaiting, &third, held_invite).await? {
                                Ok(served) => return Some(served),
                                Err(close) => close,
                            }
                        }
                    }
                }
            }
        }
    };
    refuse(dialing, sender, refused).await;
    None
}

/// The pairing's third message: the browser proves the code, says its name, and is made a
/// device of the invite's profile (`Some(Err)` is a close; `None`, the keeper gone).
async fn pair(
    dialing: &Dialing,
    awaiting: respond::PairAwaitingThird,
    third: &[u8],
    invite: crate::invites::HeldInvite,
) -> Option<Result<Served, Close>> {
    let paired = match awaiting.read_third(third, FrameOptions::default()) {
        Ok(paired) => paired,
        Err(close) => return Some(Err(close)),
    };
    let Ok(hello) = serde_json::from_slice::<PairingHello>(&paired.hello) else {
        return Some(Err(Close::Failed));
    };
    let key = *paired.key.as_bytes();
    let name = invite.name.clone().unwrap_or(hello.name);
    let enrolled = ask(dialing, |reply| Ask::Enrol {
        key,
        name,
        invite,
        reply,
    })
    .await?;
    Some(match enrolled {
        Ok(grant) => Ok(served(dialing, grant, paired.channel, None)),
        Err(said) => {
            let log = Log::new(Level::Warn, "link.enrol_failed").with("error", said);
            dialing.log.write(&log);
            Err(Close::Failed)
        }
    })
}

fn served(
    dialing: &Dialing,
    grant: DeviceGrant,
    channel: FrameChannel,
    first: Option<Vec<u8>>,
) -> Served {
    dialing.log.access(&AccessEvent::Connect {
        device: grant.device.to_string(),
        via: Via::Link,
    });
    Served {
        grant,
        channel,
        first,
    }
}

/// Closes a stream it will not serve, with the reason in the clear, and says so (the reason
/// alone: never a frame).
async fn refuse(dialing: &Dialing, sender: &mut StreamSender, close: Close) {
    dialing.log.access(&AccessEvent::Refused {
        via: Via::Link,
        status: None,
        reason: close.reason().to_owned(),
    });
    sender.close(close.code(), close.reason()).await;
}
