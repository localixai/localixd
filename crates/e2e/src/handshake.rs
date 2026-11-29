//! What both handshakes share: snow's `HandshakeState` built from our resolver, one
//! message written or read at a time, and `Split()` into a [`Session`]. The steps a pattern takes
//! are typestate (`ik`, `xx`): each consumes its state, so a message out of turn does not compile,
//! a failure leaves nothing to try again on, and no frame is sealed before the split.

use snow::{Builder, HandshakeState};
use zeroize::Zeroizing;

use crate::cipher::CipherState;
use crate::dh::{KEY_BYTES, Resolver};
use crate::error::E2eError;
use crate::frame::{FrameChannel, FrameOptions};
use crate::keys::{KeyPair, PublicKey};
use crate::pairing::Psk;

/// Noise's limit on one handshake message.
pub const MAX_HANDSHAKE_MESSAGE: usize = 65_535;

/// The two handshakes the daemon speaks; no other is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pattern {
    /// A browser opens a stream to a daemon whose static key it pinned.
    Ik,
    /// A browser and a daemon that share only a one-time code pair.
    XxPsk3,
}

impl Pattern {
    /// The protocol's full Noise name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ik => "Noise_IK_25519_AESGCM_SHA256",
            Self::XxPsk3 => "Noise_XXpsk3_25519_AESGCM_SHA256",
        }
    }

    /// The parameters snow builds the handshake from.
    ///
    /// # Errors
    /// Never for the two patterns here; the error is snow's, kept for the type.
    pub fn params(self) -> Result<snow::params::NoiseParams, snow::Error> {
        self.name().parse()
    }
}

/// What every handshake starts from.
#[derive(Debug, Clone, Copy)]
pub struct Start<'a> {
    /// This side's static key.
    pub local: &'a KeyPair,
    /// Bound into the hash: both sides must give the same bytes or the handshake fails. On a
    /// link stream it is [`crate::wire::Header::prologue`].
    pub prologue: &'a [u8],
    /// A fixed ephemeral key, for recorded vectors only; a real handshake makes a new one.
    pub fixed_ephemeral: Option<&'a KeyPair>,
}

impl<'a> Start<'a> {
    /// A real handshake's start: a fresh ephemeral key.
    #[must_use]
    pub const fn new(local: &'a KeyPair, prologue: &'a [u8]) -> Self {
        Self {
            local,
            prologue,
            fixed_ephemeral: None,
        }
    }
}

/// A handshake under way, one message at a time.
pub(crate) struct Noise {
    state: HandshakeState,
}

impl Noise {
    pub(crate) fn build(
        pattern: Pattern,
        start: Start<'_>,
        remote: Option<&PublicKey>,
        psk: Option<&Psk>,
        initiator: bool,
    ) -> Result<Self, E2eError> {
        let params = pattern.params().map_err(E2eError::Handshake)?;
        let mut builder = Builder::with_resolver(params, Box::new(Resolver))
            .prologue(start.prologue)
            .and_then(|b| b.local_private_key(start.local.secret()))
            .map_err(E2eError::Handshake)?;
        if let Some(fixed) = start.fixed_ephemeral {
            builder = builder.fixed_ephemeral_key_for_testing_only(fixed.secret());
        }
        if let Some(remote) = remote {
            builder = builder
                .remote_public_key(remote.as_bytes())
                .map_err(E2eError::Handshake)?;
        }
        if let Some(psk) = psk {
            builder = builder
                .psk(3, psk.as_bytes())
                .map_err(E2eError::Handshake)?;
        }
        let state = if initiator {
            builder.build_initiator()
        } else {
            builder.build_responder()
        };
        state
            .map(|state| Self { state })
            .map_err(E2eError::Handshake)
    }

    /// This side's next message, carrying `payload`.
    pub(crate) fn write(&mut self, payload: &[u8]) -> Result<Vec<u8>, E2eError> {
        let mut message = vec![0; MAX_HANDSHAKE_MESSAGE];
        let written = self
            .state
            .write_message(payload, &mut message)
            .map_err(|error| {
                if matches!(error, snow::Error::Input) {
                    E2eError::TooLarge("a handshake message is over 65535 bytes")
                } else {
                    E2eError::Handshake(error)
                }
            })?;
        message.truncate(written);
        Ok(message)
    }

    /// The peer's next message; its payload.
    pub(crate) fn read(&mut self, message: &[u8]) -> Result<Vec<u8>, E2eError> {
        if message.len() > MAX_HANDSHAKE_MESSAGE {
            return Err(E2eError::Malformed(
                "a handshake message is over 65535 bytes",
            ));
        }
        let mut payload = vec![0; message.len()];
        let read = self
            .state
            .read_message(message, &mut payload)
            .map_err(E2eError::Handshake)?;
        payload.truncate(read);
        Ok(payload)
    }

    /// The peer's static key once a message carried it (or the pinned one, for an `IK` initiator).
    pub(crate) fn remote_static(&self) -> Result<PublicKey, E2eError> {
        self.state
            .get_remote_static()
            .ok_or(E2eError::Malformed("no static key from the peer yet"))
            .and_then(PublicKey::from_slice)
    }

    /// Noise's `Split()`, once the last message is through.
    pub(crate) fn split(mut self) -> Result<Session, E2eError> {
        let remote_static = self.remote_static()?;
        // A conversion's error says only that the length differs, which the message says.
        let handshake_hash = <[u8; 32]>::try_from(self.state.get_handshake_hash())
            .ok()
            .ok_or(E2eError::Malformed("a SHA-256 handshake hash is 32 bytes"))?;
        let initiator = self.state.is_initiator();
        let (to_responder, to_initiator) = self.state.dangerously_get_raw_split();
        let (to_responder, to_initiator) =
            (Zeroizing::new(to_responder), Zeroizing::new(to_initiator));
        let (send, receive) = if initiator {
            (&to_responder, &to_initiator)
        } else {
            (&to_initiator, &to_responder)
        };
        Ok(Session {
            send: CipherState::new(send),
            receive: CipherState::new(receive),
            remote_static,
            handshake_hash,
        })
    }
}

/// A finished handshake: one cipher each way, and what the peer proved it holds.
#[derive(Debug)]
#[must_use = "a session carries the stream's keys"]
pub struct Session {
    send: CipherState,
    receive: CipherState,
    remote_static: PublicKey,
    handshake_hash: [u8; KEY_BYTES],
}

impl Session {
    /// The peer's static public key: proven held once a frame from the peer opens.
    #[must_use]
    pub const fn remote_static(&self) -> PublicKey {
        self.remote_static
    }

    /// Noise's handshake hash: the same on both sides, a channel binding.
    #[must_use]
    pub const fn handshake_hash(&self) -> &[u8; KEY_BYTES] {
        &self.handshake_hash
    }

    /// The stream's frames from here on.
    #[must_use]
    pub fn into_channel(self, options: FrameOptions) -> FrameChannel {
        FrameChannel::new(self.send, self.receive, options)
    }
}
