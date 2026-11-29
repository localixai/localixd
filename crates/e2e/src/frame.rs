//! The transport after a handshake: one sealed frame per ACP message,
//! which goes as one binary WebSocket frame. The plaintext is `flags(1) || body` (`codec`), sealed
//! with AES-256-GCM under its direction's next nonce (`cipher`), and each direction calls
//! `Rekey()` after every `rekey_every` messages: no timer, no message.
//!
//! The stream must deliver frames once, in order and whole: anything else (a flipped bit, a
//! dropped, repeated, reordered, cut or reflected frame) fails to open. The first failure ends
//! its direction: every later call fails `Closed`, and the caller closes the stream (`4400`).
//! Frames are not bounded by Noise's 65535 bytes: one ACP message is one frame up to the relay's
//! limit, which AES-GCM allows by far.

use std::num::NonZeroU64;

use crate::cipher::{CipherState, TAG_BYTES};
use crate::codec::{Body, Deflater, Inflater};
use crate::error::{E2eError, Failure};

/// The largest body, before compression: a frame of it, flags and tag included, is exactly the
/// relay's limit on a message (32 MiB, site/content/docs/link.md, "Streams and the spare").
pub const MAX_BODY_BYTES: usize = 32 * 1024 * 1024 - 1 - TAG_BYTES;
/// Each direction calls Noise's `Rekey()` after every this many messages.
pub const REKEY_EVERY: NonZeroU64 = match NonZeroU64::new(1 << 20) {
    Some(every) => every,
    None => NonZeroU64::MIN,
};

/// What both ends of a channel must agree on; only a test changes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameOptions {
    max_body_bytes: usize,
    rekey_every: NonZeroU64,
}

impl Default for FrameOptions {
    fn default() -> Self {
        Self {
            max_body_bytes: MAX_BODY_BYTES,
            rekey_every: REKEY_EVERY,
        }
    }
}

impl FrameOptions {
    /// The largest body a seal takes and an open inflates to.
    #[must_use]
    pub const fn with_max_body_bytes(self, max_body_bytes: usize) -> Self {
        Self {
            max_body_bytes,
            ..self
        }
    }

    /// How many messages each direction sends under one key (a test reaches a rekey in a few).
    #[must_use]
    pub const fn with_rekey_every(self, rekey_every: NonZeroU64) -> Self {
        Self {
            rekey_every,
            ..self
        }
    }
}

/// The first failure of a direction, kept so every later call fails `Closed`.
#[derive(Debug, Default)]
struct Ended(Option<Failure>);

impl Ended {
    fn check(&self) -> Result<(), E2eError> {
        self.0
            .map_or(Ok(()), |first| Err(E2eError::Closed { first }))
    }

    /// Ends the direction with `result`'s failure, if it has one.
    fn record<T>(&mut self, result: Result<T, E2eError>) -> Result<T, E2eError> {
        if let Err(error) = &result {
            self.0.get_or_insert(error.failure());
        }
        result
    }
}

/// After a message took its nonce: past every `every` messages, the next key is new.
fn rekey_due(cipher: &mut CipherState, every: NonZeroU64) -> Result<(), E2eError> {
    if cipher.nonce().is_multiple_of(every.get()) {
        cipher.rekey()?;
    }
    Ok(())
}

/// The sending direction: seals bodies into frames.
#[derive(Debug)]
pub struct Sealer {
    cipher: CipherState,
    deflater: Deflater,
    options: FrameOptions,
    ended: Ended,
}

impl Sealer {
    /// A direction over the key `Split()` gave it.
    #[must_use]
    pub fn new(cipher: CipherState, options: FrameOptions) -> Self {
        Self {
            cipher,
            deflater: Deflater::new(),
            options,
            ended: Ended::default(),
        }
    }

    /// The next frame, carrying `body`.
    ///
    /// # Errors
    /// `TooLarge` over the body limit, `Exhausted` at the end of the nonces, `Closed` after an
    /// earlier failure. Any failure ends this direction.
    pub fn seal(&mut self, body: &[u8]) -> Result<Vec<u8>, E2eError> {
        self.ended.check()?;
        let result = self.seal_now(body);
        self.ended.record(result)
    }

    fn seal_now(&mut self, body: &[u8]) -> Result<Vec<u8>, E2eError> {
        if body.len() > self.options.max_body_bytes {
            return Err(E2eError::TooLarge("a body is over the limit"));
        }
        let mut frame = Vec::with_capacity(1 + body.len() + TAG_BYTES);
        self.deflater.encode_into(body, &mut frame);
        self.cipher.encrypt(&mut frame)?;
        rekey_due(&mut self.cipher, self.options.rekey_every)?;
        Ok(frame)
    }
}

/// The receiving direction: opens frames into bodies.
#[derive(Debug)]
pub struct Opener {
    cipher: CipherState,
    inflater: Inflater,
    options: FrameOptions,
    ended: Ended,
}

impl Opener {
    /// A direction over the key `Split()` gave it.
    #[must_use]
    pub fn new(cipher: CipherState, options: FrameOptions) -> Self {
        Self {
            cipher,
            inflater: Inflater::new(),
            options,
            ended: Ended::default(),
        }
    }

    /// The body of the next frame, opened in place.
    ///
    /// # Errors
    /// `TooLarge` over the frame or body limit; `Malformed` shorter than a tag, without flags or
    /// with unknown ones; `Decrypt` when it does not open as the next frame of this direction;
    /// `Inflate` when a deflated body does not inflate; `Closed` after an earlier failure. Any
    /// failure ends this direction.
    pub fn open(&mut self, frame: Vec<u8>) -> Result<Body, E2eError> {
        self.ended.check()?;
        let result = self.open_now(frame);
        self.ended.record(result)
    }

    fn open_now(&mut self, mut frame: Vec<u8>) -> Result<Body, E2eError> {
        let most = self.options.max_body_bytes.saturating_add(1 + TAG_BYTES);
        if frame.len() > most {
            return Err(E2eError::TooLarge("a frame is over the limit"));
        }
        let opened = self.cipher.decrypt(&mut frame);
        rekey_due(&mut self.cipher, self.options.rekey_every)?;
        opened?;
        self.inflater.decode(frame, self.options.max_body_bytes)
    }
}

/// Both directions of one stream.
#[derive(Debug)]
pub struct FrameChannel {
    sealer: Sealer,
    opener: Opener,
}

impl FrameChannel {
    /// A channel over the two directions of a finished handshake.
    #[must_use]
    pub fn new(send: CipherState, receive: CipherState, options: FrameOptions) -> Self {
        Self {
            sealer: Sealer::new(send, options),
            opener: Opener::new(receive, options),
        }
    }

    /// See [`Sealer::seal`].
    ///
    /// # Errors
    /// As [`Sealer::seal`].
    pub fn seal(&mut self, body: &[u8]) -> Result<Vec<u8>, E2eError> {
        self.sealer.seal(body)
    }

    /// See [`Opener::open`].
    ///
    /// # Errors
    /// As [`Opener::open`].
    pub fn open(&mut self, frame: Vec<u8>) -> Result<Body, E2eError> {
        self.opener.open(frame)
    }

    /// The two directions apart, for a writer and a reader that run on their own.
    #[must_use]
    pub fn split(self) -> (Sealer, Opener) {
        (self.sealer, self.opener)
    }
}
