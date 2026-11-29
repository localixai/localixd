//! The daemon's end of a stream's handshake, as typestate over [`ik`](crate::ik), [`xx`](crate::xx)
//! and [`wire`](crate::wire), with no I/O (AGENTS.md P1, P3): the browser's first frame read by
//! [`first`], then one of two paths.
//!
//! ```text
//! first --Open--> IkVerdict --admit--> Opened                 (reply sent first)
//!       --Pair--> PairInvite --answer--> PairAwaitingThird --read_third--> Paired
//! ```
//!
//! Between the steps the shell decides what only it knows: whether an open's key is a device here
//! and not revoked ([`IkVerdict::key`]: else it closes `UnknownKey` or `Revoked`), and whether an
//! invite is held under a pairing's nameplate ([`PairInvite::nameplate`]: else `NoInvite`).
//! Enrolment and grants are the shell's too. Every failure here is the [`Close`] to close the
//! stream with; nothing a frame holds is kept in it.

use crate::frame::{FrameChannel, FrameOptions};
use crate::handshake::Start;
use crate::ik::{IkAnswering, IkResponder};
use crate::keys::{KeyPair, PublicKey};
use crate::pairing::{Nameplate, Psk};
use crate::wire::{Close, Header, Opening, OpeningError};
use crate::xx::{XxAwaitingThird, XxResponder};

/// What the browser's first frame asks for.
#[must_use = "a first frame is answered or its stream closed"]
pub enum First {
    /// `IK` to this daemon's key: message 1 read, the browser's key known, not yet answered.
    Open(IkVerdict),
    /// `XXpsk3` under the invite of a nameplate: nothing read yet but the nameplate.
    Pair(PairInvite),
}

/// Reads the browser's first frame under this daemon's `identity`.
///
/// # Errors
/// [`Close::Outdated`] for an empty frame or an unknown first byte; [`Close::Failed`] for a
/// pairing cut inside its nameplate; [`Close::KeyMismatch`] when an open's message 1 does not
/// open (the browser pinned another key, or the relay changed it).
pub fn first(identity: &KeyPair, frame: &[u8]) -> Result<First, Close> {
    let opening = Opening::read(frame).map_err(OpeningError::close)?;
    match opening.header {
        Header::Open => {
            let prologue = Header::Open.prologue();
            let responder = IkResponder::new(Start::new(identity, &prologue))
                .map_err(|_built| Close::Failed)?;
            let (answering, first) = responder
                .read_first(opening.message)
                .map_err(|_unopened| Close::KeyMismatch)?;
            let key = answering.remote_static().map_err(|_no_key| Close::Failed)?;
            Ok(First::Open(IkVerdict {
                answering: Box::new(answering),
                key,
                first,
            }))
        }
        Header::Pair(nameplate) => Ok(First::Pair(PairInvite {
            nameplate,
            message: opening.message.to_vec(),
        })),
    }
}

/// An open whose message 1 opened: the browser's key, for the shell to look up.
#[must_use = "an open is admitted or its stream closed"]
pub struct IkVerdict {
    /// Boxed: snow's handshake state is large, and a pairing's first frame holds only bytes.
    answering: Box<IkAnswering>,
    key: PublicKey,
    first: Vec<u8>,
}

impl IkVerdict {
    /// The browser's static key, as message 1 carried it.
    #[must_use]
    pub const fn key(&self) -> &PublicKey {
        &self.key
    }

    /// Lets the browser in: message 2 written (an empty payload) and the
    /// stream's frames from here on.
    ///
    /// # Errors
    /// [`Close::Failed`] when message 2 cannot be written.
    pub fn admit(self, options: FrameOptions) -> Result<Opened, Close> {
        let (session, reply) = self
            .answering
            .write_answer(b"")
            .map_err(|_unwritten| Close::Failed)?;
        Ok(Opened {
            reply,
            channel: session.into_channel(options),
            first: self.first,
            key: self.key,
        })
    }
}

/// An open let in.
#[derive(Debug)]
#[must_use = "the reply is sent before any frame"]
pub struct Opened {
    /// Message 2, sent before anything else on the stream.
    pub reply: Vec<u8>,
    /// The stream's sealed frames, both ways.
    pub channel: FrameChannel,
    /// Message 1's payload: the browser's first ACP message.
    pub first: Vec<u8>,
    /// The browser's static key.
    pub key: PublicKey,
}

/// A pairing's first frame: its nameplate, for the shell to take the invite of.
#[must_use = "a pairing is answered or its stream closed"]
pub struct PairInvite {
    nameplate: Nameplate,
    message: Vec<u8>,
}

impl PairInvite {
    /// The nameplate the invite is held under.
    #[must_use]
    pub const fn nameplate(&self) -> &Nameplate {
        &self.nameplate
    }

    /// Reads message 1 under the invite's `psk` and writes message 2 (an empty payload).
    ///
    /// # Errors
    /// [`Close::Failed`] when message 1 is refused (cut, a low-order key) or message 2 cannot be
    /// written.
    pub fn answer(
        self,
        identity: &KeyPair,
        psk: &Psk,
    ) -> Result<(PairAwaitingThird, Vec<u8>), Close> {
        let prologue = Header::Pair(self.nameplate).prologue();
        let (answering, _empty) = XxResponder::new(Start::new(identity, &prologue), psk)
            .and_then(|responder| responder.read_first(&self.message))
            .map_err(|_refused| Close::Failed)?;
        let (awaiting, second) = answering
            .write_second(b"")
            .map_err(|_unwritten| Close::Failed)?;
        Ok((PairAwaitingThird(awaiting), second))
    }
}

/// A pairing answered, waiting for the browser's key and name.
#[must_use = "the pairing is finished only by the third message"]
pub struct PairAwaitingThird(XxAwaitingThird);

impl PairAwaitingThird {
    /// Reads message 3: the browser proved it holds the invite's code.
    ///
    /// # Errors
    /// [`Close::Failed`] under another pre-shared key (a wrong code) or a changed message.
    pub fn read_third(self, frame: &[u8], options: FrameOptions) -> Result<Paired, Close> {
        let (session, hello) = self
            .0
            .read_third(frame)
            .map_err(|_unopened| Close::Failed)?;
        Ok(Paired {
            key: session.remote_static(),
            hello,
            channel: session.into_channel(options),
        })
    }
}

/// A browser paired, to be made a device by the shell.
#[derive(Debug)]
#[must_use = "a paired browser is enrolled or its stream closed"]
pub struct Paired {
    /// The browser's static key.
    pub key: PublicKey,
    /// Message 3's payload: `{"name": …}` as JSON, parsed by the shell.
    pub hello: Vec<u8>,
    /// The stream's sealed frames, both ways.
    pub channel: FrameChannel,
}
