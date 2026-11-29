//! Pairing codes: 60 random bits as 12 Crockford characters, shown
//! `XXXX-XXXX-XXXX`, and the two keys a code gives: K = PBKDF2-SHA256(the 12 characters,
//! `localix-pair/1`, 200 000 rounds), then the nameplate (16 bytes) and the `XXpsk3` pre-shared key
//! (32 bytes) as HKDF-SHA256 expansions of K under their own labels, so neither tells anything
//! about the other. The server is told the nameplate to route the pairing; only the browser and
//! the daemon know the key.

use std::fmt;

use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::crockford::{encode, grouped, read};
use crate::dh::{KEY_BYTES, fill_random};
use crate::error::E2eError;

/// Characters of a code: 60 bits.
pub const PAIRING_CODE_CHARACTERS: usize = 12;
/// PBKDF2-SHA256 rounds: the cost of every guess at a code, which lives 10 minutes. Changing it
/// changes every code's keys, so it moves only with the salt's version.
pub const PAIRING_ITERATIONS: u32 = 200_000;
/// The salt names the scheme and its version: a new scheme takes a new salt.
pub const PAIRING_SALT: &str = "localix-pair/1";
/// Bytes of a nameplate.
pub const NAMEPLATE_BYTES: usize = 16;
/// Bytes of a pre-shared key.
pub const PSK_BYTES: usize = 32;

/// A pairing code, its 12 characters normalized. A secret while it lives: zeroized on drop,
/// shown only by `Display`, never by `Debug`, and not comparable (a secret's equality would not
/// run in constant time).
#[derive(Clone)]
pub struct PairingCode(Zeroizing<[u8; PAIRING_CODE_CHARACTERS]>);

/// Text that is not a pairing code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a pairing code")]
pub struct NotAPairingCode;

impl PairingCode {
    /// A new code from the system's random source.
    ///
    /// # Errors
    /// `Random` when the random source fails.
    pub fn generate() -> Result<Self, E2eError> {
        let mut entropy = Zeroizing::new([0; 8]);
        fill_random(&mut entropy[..]).map_err(E2eError::Random)?;
        Ok(Self::from_entropy(&entropy))
    }

    /// The code of 64 random bits (the first 60 are used), for a caller with its own source.
    #[must_use]
    pub fn from_entropy(entropy: &[u8; 8]) -> Self {
        Self(Zeroizing::new(encode(entropy)))
    }

    /// A typed code: any case, hyphens and spaces ignored, I and L read as 1 and O as 0.
    ///
    /// # Errors
    /// `NotAPairingCode` when anything else is left or it is not 12 characters.
    pub fn parse(text: &str) -> Result<Self, NotAPairingCode> {
        read(text)
            .map(|chars| Self(Zeroizing::new(chars)))
            .ok_or(NotAPairingCode)
    }

    /// The code's nameplate and pre-shared key (some 200 000 SHA-256 rounds: tens of
    /// milliseconds; the caller runs it off its event loop).
    #[must_use]
    pub fn keys(&self) -> PairingKeys {
        let mut k = Zeroizing::new([0_u8; KEY_BYTES]);
        pbkdf2::pbkdf2_hmac::<Sha256>(
            &self.0[..],
            PAIRING_SALT.as_bytes(),
            PAIRING_ITERATIONS,
            &mut k[..],
        );
        let hkdf = Hkdf::<Sha256>::new(Some(&[]), &k[..]);
        let mut nameplate = [0; NAMEPLATE_BYTES];
        let mut psk = Zeroizing::new([0; PSK_BYTES]);
        // HKDF-SHA256 expands up to 8160 bytes; 16 and 32 always fit.
        let expanded = hkdf
            .expand(b"nameplate", &mut nameplate)
            .and_then(|()| hkdf.expand(b"psk", &mut psk[..]));
        debug_assert!(expanded.is_ok(), "HKDF-SHA256 refused 16 or 32 bytes");
        PairingKeys {
            nameplate: Nameplate(nameplate),
            psk: Psk(psk),
        }
    }
}

impl fmt::Display for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        grouped(&self.0[..], f)
    }
}

impl fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingCode(..)")
    }
}

/// What a code gives.
#[derive(Debug, Clone)]
pub struct PairingKeys {
    /// What the server is told, to route the pairing: it learns nothing of the key from it.
    pub nameplate: Nameplate,
    /// The `XXpsk3` pre-shared key, known only to the browser and the daemon.
    pub psk: Psk,
}

/// A pairing's nameplate: 16 bytes after the `pair` byte, and the invite's key (32 hex).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Nameplate([u8; NAMEPLATE_BYTES]);

impl Nameplate {
    /// A nameplate from its bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; NAMEPLATE_BYTES]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; NAMEPLATE_BYTES] {
        &self.0
    }
}

impl fmt::Display for Nameplate {
    /// Lowercase hex, as the invite method and the daemon's table of invites write it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// An `XXpsk3` pre-shared key: zeroized on drop, never printed, not comparable.
#[derive(Clone)]
pub struct Psk(Zeroizing<[u8; PSK_BYTES]>);

impl Psk {
    /// A key from its bytes (the invite method's 64 hex, decoded).
    #[must_use]
    pub fn from_bytes(bytes: [u8; PSK_BYTES]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The raw bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; PSK_BYTES] {
        &self.0
    }
}

impl fmt::Debug for Psk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Psk(..)")
    }
}
