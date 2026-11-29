//! `Noise_IK_25519_AESGCM_SHA256`: a browser opens a stream to a daemon whose static key it
//! pinned (site/content/docs/link.md, "Opening: IK", messages 1 and 2). Two messages, each a state:
//!
//! ```text
//! browser  IkInitiator --write_first--> IkAwaitingAnswer --read_answer--> Session
//! daemon   IkResponder --read_first---> IkAnswering      --write_answer-> Session
//! ```
//!
//! Between its two steps the daemon holds `IkAnswering` and looks the browser's key up
//! ([`IkAnswering::remote_static`]) before it answers or closes the stream.

use crate::error::E2eError;
use crate::handshake::{Noise, Pattern, Session, Start};
use crate::keys::PublicKey;

/// The browser before its first message.
#[must_use = "a handshake does nothing until its first message is written"]
pub struct IkInitiator(Noise);

/// The browser after its first message, waiting for the daemon's answer.
#[must_use = "the handshake is finished only by the answer"]
pub struct IkAwaitingAnswer(Noise);

/// The daemon before the browser's first message.
#[must_use = "a handshake does nothing until the first message is read"]
pub struct IkResponder(Noise);

/// The daemon after the browser's first message: it knows the browser's key, not yet answered.
#[must_use = "the handshake is finished only by the answer"]
pub struct IkAnswering(Noise);

impl IkInitiator {
    /// A browser's handshake to the daemon whose static key is `pinned`.
    ///
    /// # Errors
    /// snow's, if it cannot build the state (it always can for these parameters).
    pub fn new(start: Start<'_>, pinned: &PublicKey) -> Result<Self, E2eError> {
        Noise::build(Pattern::Ik, start, Some(pinned), None, true).map(Self)
    }

    /// Message 1, `e || enc(s) || enc(payload)`: the payload is the browser's `initialize`.
    ///
    /// # Errors
    /// `TooLarge` when the message would pass 65535 bytes.
    pub fn write_first(mut self, payload: &[u8]) -> Result<(IkAwaitingAnswer, Vec<u8>), E2eError> {
        let message = self.0.write(payload)?;
        Ok((IkAwaitingAnswer(self.0), message))
    }
}

impl IkAwaitingAnswer {
    /// Message 2, the daemon's answer: the session and the answer's payload.
    ///
    /// # Errors
    /// `Decrypt` when it does not open (another key answered, or the relay changed it),
    /// `Malformed` when it is cut.
    pub fn read_answer(mut self, message: &[u8]) -> Result<(Session, Vec<u8>), E2eError> {
        let payload = self.0.read(message)?;
        Ok((self.0.split()?, payload))
    }
}

impl IkResponder {
    /// A daemon's side of an open, under its identity.
    ///
    /// # Errors
    /// snow's, if it cannot build the state (it always can for these parameters).
    pub fn new(start: Start<'_>) -> Result<Self, E2eError> {
        Noise::build(Pattern::Ik, start, None, None, false).map(Self)
    }

    /// Message 1 from the browser: its `initialize`, and the state that knows its key.
    ///
    /// # Errors
    /// `Decrypt` when it does not open: the browser pinned another key than this one, or the
    /// relay changed it (the daemon closes `4400 key_mismatch`); `Key` for a low-order key.
    pub fn read_first(mut self, message: &[u8]) -> Result<(IkAnswering, Vec<u8>), E2eError> {
        let payload = self.0.read(message)?;
        Ok((IkAnswering(self.0), payload))
    }
}

impl IkAnswering {
    /// The browser's static key, as message 1 carried it: proven held only once the browser's
    /// first frame opens.
    ///
    /// # Errors
    /// Never after a read first message; the type keeps snow's `Option` honest.
    pub fn remote_static(&self) -> Result<PublicKey, E2eError> {
        self.0.remote_static()
    }

    /// Message 2, `e || enc(payload)`, and the session.
    ///
    /// # Errors
    /// `TooLarge` when the message would pass 65535 bytes.
    pub fn write_answer(mut self, payload: &[u8]) -> Result<(Session, Vec<u8>), E2eError> {
        let message = self.0.write(payload)?;
        Ok((self.0.split()?, message))
    }
}
