//! A stream the link opened: opaque binary frames, one
//! frame one message, each at most `most` bytes. A text frame closes it `1003 binary frames only`,
//! a frame over the bound `1008 message too large`; pings are answered and never surface.
//!
//! One task owns the socket, so reading and writing never wait on each other's half: frames in
//! go to [`StreamFrames`] through a channel of one (a reader that does not read stops the task
//! reading the socket, so the peer's TCP window closes: S6), frames out come from
//! [`StreamSender`], which waits while the socket holds more than [`MOST_BUFFERED`] toward a slow
//! peer (a semaphore of bytes released as each frame is written). The task ends with the socket, or once both halves are dropped.

use std::sync::Arc;

use futures::{SinkExt as _, StreamExt as _};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{Error, Message};

use super::Socket;
use super::control::ended_by;

/// The most a stream holds toward its peer before a send waits.
pub const MOST_BUFFERED: usize = 4 * 1024 * 1024;

/// Close code for a text frame: link streams carry binary frames only.
const TEXT_CLOSE: u16 = 1003;
/// Close code for a frame past the bound.
const POLICY_CLOSE: u16 = 1008;

/// How a stream ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEnd {
    /// The service closed it: its close code (1005 for none) and reason; 1006 when the
    /// connection ended without a close frame.
    Peer {
        /// The close code.
        code: u16,
        /// The reason, as sent.
        reason: String,
    },
    /// This end closed it: the sender's close, or a frame refused (1003, 1008).
    Here {
        /// The close code.
        code: u16,
        /// The reason.
        reason: String,
    },
    /// The socket failed.
    Failed,
}

/// The socket is gone: nothing more can be sent on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the stream is closed")]
pub struct Gone;

/// What the sender asks of the task.
enum Out {
    Frame(Vec<u8>, OwnedSemaphorePermit),
    Close(u16, String),
}

/// What the task hands the reader.
enum In {
    Frame(Vec<u8>),
    End(StreamEnd),
}

/// A stream dialled and its task started, not yet split.
#[derive(Debug)]
pub struct StreamSocket {
    sender: StreamSender,
    frames: StreamFrames,
}

impl StreamSocket {
    pub(super) fn new(socket: Socket) -> Self {
        let (out, commands) = mpsc::channel(8);
        let (heard, incoming) = mpsc::channel(1);
        tokio::spawn(run(socket, commands, heard));
        Self {
            sender: StreamSender {
                out,
                room: Arc::new(Semaphore::new(MOST_BUFFERED)),
            },
            frames: StreamFrames {
                incoming,
                ended: None,
            },
        }
    }

    /// The writing half and the reading half, each for its own task.
    #[must_use]
    pub fn split(self) -> (StreamSender, StreamFrames) {
        (self.sender, self.frames)
    }
}

/// Sends a stream's frames.
#[derive(Debug)]
pub struct StreamSender {
    out: mpsc::Sender<Out>,
    room: Arc<Semaphore>,
}

impl StreamSender {
    /// Sends one binary frame, first waiting while the socket holds more than
    /// [`MOST_BUFFERED`]; a frame larger than that waits for the socket to hold nothing.
    ///
    /// # Errors
    /// [`Gone`] once the stream ended.
    pub async fn send(&mut self, frame: Vec<u8>) -> Result<(), Gone> {
        let wanted = u32::try_from(frame.len().clamp(1, MOST_BUFFERED)).map_err(|_big| Gone)?;
        let permit = Arc::clone(&self.room)
            .acquire_many_owned(wanted)
            .await
            .map_err(|_closed| Gone)?;
        self.out
            .send(Out::Frame(frame, permit))
            .await
            .map_err(|_gone| Gone)
    }

    /// Closes the stream with `code` and `reason`, after the frames already sent. A stream
    /// already gone needs nothing.
    pub async fn close(&mut self, code: u16, reason: &str) {
        let _gone = self.out.send(Out::Close(code, reason.to_owned())).await;
    }
}

/// Receives a stream's frames.
#[derive(Debug)]
pub struct StreamFrames {
    incoming: mpsc::Receiver<In>,
    ended: Option<StreamEnd>,
}

impl StreamFrames {
    /// The next binary frame, whole; `None` once the stream ended ([`StreamFrames::ended`]
    /// says how). Cancel-safe.
    pub async fn next(&mut self) -> Option<Vec<u8>> {
        if self.ended.is_some() {
            return None;
        }
        match self.incoming.recv().await {
            Some(In::Frame(frame)) => Some(frame),
            Some(In::End(end)) => {
                self.ended = Some(end);
                None
            }
            None => {
                self.ended = Some(StreamEnd::Failed);
                None
            }
        }
    }

    /// How the stream ended, once [`StreamFrames::next`] said it did.
    #[must_use]
    pub fn ended(&self) -> Option<StreamEnd> {
        self.ended.clone()
    }
}

/// The stream's one task: frames out as they are sent, frames in as the reader makes room. The
/// socket is read only while a place for the next frame is reserved, so a reader that does not
/// read stops the reading here, never the writing.
async fn run(socket: Socket, commands: mpsc::Receiver<Out>, heard: mpsc::Sender<In>) {
    let (mut sink, mut source) = socket.split();
    let mut commands = Some(commands);
    let mut reading = true;
    let mut slot = None;
    let end = loop {
        if commands.is_none() && !reading {
            // Both halves are dropped: nobody needs the stream.
            return;
        }
        tokio::select! {
            command = next_command(&mut commands) => match command {
                Some(Out::Frame(frame, permit)) => {
                    let sent = sink.send(Message::Binary(frame.into())).await;
                    drop(permit);
                    if let Err(error) = sent {
                        break failure(&error);
                    }
                }
                Some(Out::Close(code, reason)) => break close(&mut sink, code, reason).await,
                None => commands = None,
            },
            reserved = heard.reserve(), if reading && slot.is_none() => match reserved {
                Ok(reserved) => slot = Some(reserved),
                Err(_closed) => reading = false,
            },
            message = source.next(), if slot.is_some() => match message {
                Some(Ok(Message::Binary(frame))) => {
                    if let Some(slot) = slot.take() {
                        slot.send(In::Frame(frame.into()));
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => {}
                Some(Ok(Message::Text(_))) => {
                    break close(&mut sink, TEXT_CLOSE, "binary frames only".to_owned()).await;
                }
                Some(Ok(Message::Close(frame))) => {
                    break frame.map_or_else(
                        || peer(CloseCode::Status.into(), String::new()),
                        |frame| peer(frame.code.into(), frame.reason.as_str().to_owned()),
                    );
                }
                Some(Err(Error::Capacity(_))) => {
                    break close(&mut sink, POLICY_CLOSE, "message too large".to_owned()).await;
                }
                Some(Err(error)) => break failure(&error),
                None => break peer(CloseCode::Abnormal.into(), String::new()),
            },
        }
    };
    match slot {
        Some(slot) => slot.send(In::End(end)),
        // The reader may be gone; then nobody is left to tell.
        None => drop(heard.send(In::End(end)).await),
    }
}

/// The sender's next command; never, once the sender is gone.
async fn next_command(commands: &mut Option<mpsc::Receiver<Out>>) -> Option<Out> {
    match commands {
        Some(commands) => commands.recv().await,
        None => std::future::pending().await,
    }
}

/// The close frame sent, best effort: the stream ends here either way.
async fn close<S>(sink: &mut S, code: u16, reason: String) -> StreamEnd
where
    S: futures::Sink<Message> + Unpin,
{
    let frame = CloseFrame {
        code: code.into(),
        reason: reason.as_str().into(),
    };
    let _sent = sink.send(Message::Close(Some(frame))).await;
    StreamEnd::Here { code, reason }
}

const fn peer(code: u16, reason: String) -> StreamEnd {
    StreamEnd::Peer { code, reason }
}

fn failure(error: &Error) -> StreamEnd {
    if ended_by(error) == "the socket failed" {
        StreamEnd::Failed
    } else {
        peer(CloseCode::Abnormal.into(), String::new())
    }
}
