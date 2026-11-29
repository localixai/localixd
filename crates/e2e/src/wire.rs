//! The clear part of a link stream: the first frame, the browser's, starts with a byte that names
//! the handshake after it (`0x01` open over `IK`, `0x02` pair over `XXpsk3` followed by the 16-byte
//! nameplate). The prologue of both handshakes is `localix-e2e/1\0` and that header, so nothing
//! sent in the clear can be changed unseen. And how the daemon closes a stream it will not serve.

use crate::pairing::{NAMEPLATE_BYTES, Nameplate};

/// The start of every prologue.
pub const PROLOGUE_LABEL: &[u8] = b"localix-e2e/1\0";

/// The byte of an open (`E2E_KIND_BYTES.open`).
const OPEN: u8 = 0x01;
/// The byte of a pairing (`E2E_KIND_BYTES.pair`).
const PAIR: u8 = 0x02;

/// The clear header of a stream's first frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Header {
    /// `0x01`: `IK` to a daemon whose key the browser pinned.
    Open,
    /// `0x02 || nameplate`: `XXpsk3` under an invite's pre-shared key.
    Pair(Nameplate),
}

impl Header {
    /// The header's bytes, which the first handshake message follows.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(1 + NAMEPLATE_BYTES);
        match self {
            Self::Open => bytes.push(OPEN),
            Self::Pair(nameplate) => {
                bytes.push(PAIR);
                bytes.extend_from_slice(nameplate.as_bytes());
            }
        }
        bytes
    }

    /// The handshake's prologue: the label, then the header.
    #[must_use]
    pub fn prologue(&self) -> Vec<u8> {
        let mut prologue = PROLOGUE_LABEL.to_vec();
        prologue.extend_from_slice(&self.bytes());
        prologue
    }

    /// The first frame: the header, then the first handshake message.
    #[must_use]
    pub fn frame(&self, message: &[u8]) -> Vec<u8> {
        let mut frame = self.bytes();
        frame.extend_from_slice(message);
        frame
    }
}

/// A stream's first frame, read: its header and the handshake message after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opening<'a> {
    /// What the browser asks for.
    pub header: Header,
    /// The first handshake message.
    pub message: &'a [u8],
}

/// A first frame the daemon cannot read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OpeningError {
    /// The first byte is no kind this daemon knows (or there is none): close `4426 update`.
    #[error("the first byte names no handshake this daemon knows")]
    Unknown,
    /// A pairing without its whole nameplate: close `4400 e2e_failed`.
    #[error("a pairing without its nameplate")]
    NoNameplate,
}

impl OpeningError {
    /// How the daemon closes the stream.
    #[must_use]
    pub const fn close(self) -> Close {
        match self {
            Self::Unknown => Close::Outdated,
            Self::NoNameplate => Close::Failed,
        }
    }
}

impl<'a> Opening<'a> {
    /// The header of `frame` and the handshake message after it.
    ///
    /// # Errors
    /// `Unknown` for an empty frame or an unknown first byte; `NoNameplate` for a pairing cut
    /// inside its nameplate.
    pub fn read(frame: &'a [u8]) -> Result<Self, OpeningError> {
        match frame.split_first() {
            Some((&OPEN, message)) => Ok(Self {
                header: Header::Open,
                message,
            }),
            Some((&PAIR, rest)) => {
                let (nameplate, message) = rest
                    .split_first_chunk::<NAMEPLATE_BYTES>()
                    .ok_or(OpeningError::NoNameplate)?;
                Ok(Self {
                    header: Header::Pair(Nameplate::from_bytes(*nameplate)),
                    message,
                })
            }
            Some(_) | None => Err(OpeningError::Unknown),
        }
    }
}

/// How the daemon closes a link stream it will not serve (`E2E_CLOSE`, `E2E_CLOSE_REASONS`),
/// each with its reason in the clear for the browser to tell its states apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Close {
    /// A frame did not open or was out of place: tampered, dropped, repeated, reordered.
    Failed,
    /// An open's first message did not open: another key pinned, or the relay changed it.
    KeyMismatch,
    /// The browser's key is no device here.
    UnknownKey,
    /// Its device was revoked or narrowed out.
    Revoked,
    /// No invite under the nameplate, or it ran out or was taken.
    NoInvite,
    /// The first byte is no kind this daemon knows.
    Outdated,
}

impl Close {
    /// The WebSocket close code.
    #[must_use]
    pub const fn code(self) -> u16 {
        match self {
            Self::Failed | Self::KeyMismatch => 4400,
            Self::UnknownKey | Self::Revoked | Self::NoInvite => 4403,
            Self::Outdated => 4426,
        }
    }

    /// The close reason, in the clear.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Failed => "e2e_failed",
            Self::KeyMismatch => "key_mismatch",
            Self::UnknownKey => "unknown_key",
            Self::Revoked => "revoked",
            Self::NoInvite => "no_invite",
            Self::Outdated => "update",
        }
    }
}
