//! `Noise_XXpsk3_25519_AESGCM_SHA256`: a browser and a daemon that share only a one-time code's
//! pre-shared key pair (site/content/docs/link.md, "Pairing: `XXpsk3`", messages 1 to 3). Three messages:
//!
//! ```text
//! browser  XxInitiator --write_first--> XxAwaitingSecond --read_second--> XxConfirming
//!                                                         --write_third--> Session
//! daemon   XxResponder --read_first---> XxAnswering --write_second--> XxAwaitingThird
//!                                                         --read_third---> Session
//! ```
//!
//! Only once the daemon's first frame opens has it proved it held the code, and the browser pins
//! its key then ([`Session::remote_static`]), never before.

use crate::error::E2eError;
use crate::handshake::{Noise, Pattern, Session, Start};
use crate::keys::PublicKey;
use crate::pairing::Psk;

/// The browser before its first message.
#[must_use = "a handshake does nothing until its first message is written"]
pub struct XxInitiator(Noise);

/// The browser after message 1, waiting for the daemon's.
#[must_use = "the handshake goes on with the daemon's message"]
pub struct XxAwaitingSecond(Noise);

/// The browser after message 2: it knows the daemon's key and sends its own.
#[must_use = "the handshake is finished only by the third message"]
pub struct XxConfirming(Noise);

/// The daemon before the browser's first message.
#[must_use = "a handshake does nothing until the first message is read"]
pub struct XxResponder(Noise);

/// The daemon after message 1, to answer.
#[must_use = "the handshake goes on with the daemon's message"]
pub struct XxAnswering(Noise);

/// The daemon after message 2, waiting for the browser's key.
#[must_use = "the handshake is finished only by the third message"]
pub struct XxAwaitingThird(Noise);

impl XxInitiator {
    /// A browser's pairing under the code's pre-shared key.
    ///
    /// # Errors
    /// snow's, if it cannot build the state (it always can for these parameters).
    pub fn new(start: Start<'_>, psk: &Psk) -> Result<Self, E2eError> {
        Noise::build(Pattern::XxPsk3, start, None, Some(psk), true).map(Self)
    }

    /// Message 1, `e || enc(payload)` (the wire sends it empty).
    ///
    /// # Errors
    /// `TooLarge` when the message would pass 65535 bytes.
    pub fn write_first(mut self, payload: &[u8]) -> Result<(XxAwaitingSecond, Vec<u8>), E2eError> {
        let message = self.0.write(payload)?;
        Ok((XxAwaitingSecond(self.0), message))
    }
}

impl XxAwaitingSecond {
    /// Message 2 from the daemon, `e || enc(s) || enc(payload)`.
    ///
    /// # Errors
    /// `Decrypt` under another pre-shared key or a changed message; `Malformed` when cut.
    pub fn read_second(mut self, message: &[u8]) -> Result<(XxConfirming, Vec<u8>), E2eError> {
        let payload = self.0.read(message)?;
        Ok((XxConfirming(self.0), payload))
    }
}

impl XxConfirming {
    /// The daemon's static key from message 2: pin it only once its first frame opens.
    ///
    /// # Errors
    /// Never after message 2; the type keeps snow's `Option` honest.
    pub fn remote_static(&self) -> Result<PublicKey, E2eError> {
        self.0.remote_static()
    }

    /// Message 3, `enc(s) || enc(payload)`: the payload is `{"name": "..."}`. The session.
    ///
    /// # Errors
    /// `TooLarge` when the message would pass 65535 bytes.
    pub fn write_third(mut self, payload: &[u8]) -> Result<(Session, Vec<u8>), E2eError> {
        let message = self.0.write(payload)?;
        Ok((self.0.split()?, message))
    }
}

impl XxResponder {
    /// A daemon's side of a pairing, under its identity and the invite's pre-shared key.
    ///
    /// # Errors
    /// snow's, if it cannot build the state (it always can for these parameters).
    pub fn new(start: Start<'_>, psk: &Psk) -> Result<Self, E2eError> {
        Noise::build(Pattern::XxPsk3, start, None, Some(psk), false).map(Self)
    }

    /// Message 1 from the browser.
    ///
    /// # Errors
    /// `Decrypt` when changed, `Malformed` when cut, `Key` for a low-order key.
    pub fn read_first(mut self, message: &[u8]) -> Result<(XxAnswering, Vec<u8>), E2eError> {
        let payload = self.0.read(message)?;
        Ok((XxAnswering(self.0), payload))
    }
}

impl XxAnswering {
    /// Message 2, `e || enc(s) || enc(payload)` (the wire sends it empty).
    ///
    /// # Errors
    /// `TooLarge` when the message would pass 65535 bytes.
    pub fn write_second(mut self, payload: &[u8]) -> Result<(XxAwaitingThird, Vec<u8>), E2eError> {
        let message = self.0.write(payload)?;
        Ok((XxAwaitingThird(self.0), message))
    }
}

impl XxAwaitingThird {
    /// Message 3 from the browser: the session (whose remote static is the browser's key) and
    /// the browser's name as it sent it.
    ///
    /// # Errors
    /// `Decrypt` under another pre-shared key (a wrong code) or a changed message.
    pub fn read_third(mut self, message: &[u8]) -> Result<(Session, Vec<u8>), E2eError> {
        let payload = self.0.read(message)?;
        Ok((self.0.split()?, payload))
    }
}
