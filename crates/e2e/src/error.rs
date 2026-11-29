//! Every way the encrypted channel can fail, the same failures the browser's side tells apart.
//! None is recoverable: the side that sees one closes the stream (`4400`, `e2e_failed`), so a
//! tampered, dropped, repeated or reordered message never leaves the stream usable. The reason is
//! for the log and the tests, never for the peer.

use thiserror::Error;

/// The kind of a failure: `E2E_FAILURES`, member for member, and `Random`, which `WebCrypto` has no
/// way to report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Failure {
    /// A message did not decrypt: tampered, dropped, repeated, reordered or from the other side.
    Decrypt,
    /// A message's shape is wrong: too short, unknown flags, a handshake message out of size.
    Malformed,
    /// A body is over the limit, before sealing or after inflating.
    TooLarge,
    /// A compressed body did not inflate.
    Inflate,
    /// A Diffie-Hellman result was refused (a low-order public key).
    Key,
    /// A call out of turn. The typestate makes most impossible; snow may still report one.
    State,
    /// The 64-bit nonce of a direction is used up.
    Exhausted,
    /// An earlier failure ended this direction of the channel.
    Closed,
    /// The system's random source failed (a new key or code could not be made).
    Random,
}

impl Failure {
    /// Its name, as the browser's side, the tests and the logs say it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Decrypt => "decrypt",
            Self::Malformed => "malformed",
            Self::TooLarge => "too_large",
            Self::Inflate => "inflate",
            Self::Key => "key",
            Self::State => "state",
            Self::Exhausted => "exhausted",
            Self::Closed => "closed",
            Self::Random => "random",
        }
    }
}

/// A failed handshake step, seal or open, with its cause where a library gave one.
#[derive(Debug, Error)]
pub enum E2eError {
    /// A handshake message was refused by snow; the kind follows snow's error.
    #[error("the handshake failed")]
    Handshake(#[source] snow::Error),
    /// A frame did not decrypt under this direction's key and nonce.
    #[error("a frame did not decrypt")]
    Decrypt,
    /// A message's shape is wrong.
    #[error("malformed: {0}")]
    Malformed(&'static str),
    /// A body or message is over its limit.
    #[error("too large: {0}")]
    TooLarge(&'static str),
    /// A compressed body did not inflate.
    #[error("a compressed body did not inflate")]
    Inflate,
    /// The 64-bit nonce of a direction is used up.
    #[error("the nonce of this direction is used up")]
    Exhausted,
    /// An earlier failure ended this direction; `first` is what that failure was.
    #[error("an earlier failure ({}) ended this channel", first.as_str())]
    Closed {
        /// The kind of the failure that ended the direction.
        first: Failure,
    },
    /// The system's random source failed.
    #[error("the random source failed")]
    Random(#[source] snow::Error),
}

impl E2eError {
    /// What kind of failure this is.
    #[must_use]
    pub const fn failure(&self) -> Failure {
        match self {
            Self::Handshake(cause) => match cause {
                snow::Error::Decrypt => Failure::Decrypt,
                snow::Error::Dh => Failure::Key,
                snow::Error::Input | snow::Error::Pattern(_) => Failure::Malformed,
                snow::Error::Rng => Failure::Random,
                // snow's `Error` is `non_exhaustive`: a variant it adds is a state problem until
                // it is given a kind here.
                snow::Error::Init(_) | snow::Error::Prereq(_) | snow::Error::State(_) | _ => {
                    Failure::State
                }
            },
            Self::Decrypt => Failure::Decrypt,
            Self::Malformed(_) => Failure::Malformed,
            Self::TooLarge(_) => Failure::TooLarge,
            Self::Inflate => Failure::Inflate,
            Self::Exhausted => Failure::Exhausted,
            Self::Closed { .. } => Failure::Closed,
            Self::Random(_) => Failure::Random,
        }
    }
}
