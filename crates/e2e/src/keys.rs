//! X25519 keys as both ends of a stream keep them: the public half as its 32 raw bytes, the
//! private half never printed and zeroized on drop, and the PKCS #8 form the daemon's identity
//! has on disk.

use std::fmt;

use zeroize::Zeroizing;

use crate::dh::{KEY_BYTES, fill_random, public_of};
use crate::error::E2eError;

/// PKCS #8 for an X25519 private key is this fixed DER prefix and the 32 raw bytes (RFC 8410).
const PKCS8_PREFIX: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x04, 0x22, 0x04, 0x20,
];

/// Bytes of an X25519 private key in PKCS #8.
pub const PKCS8_BYTES: usize = PKCS8_PREFIX.len() + KEY_BYTES;

/// An X25519 public key, 32 raw bytes: what a browser pins and a device is known by.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey([u8; KEY_BYTES]);

impl PublicKey {
    /// A key from its raw bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; KEY_BYTES]) -> Self {
        Self(bytes)
    }

    /// A key from bytes read off the wire or a file.
    ///
    /// # Errors
    /// `Malformed` when they are not 32 bytes.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, E2eError> {
        // A conversion's error says only that the length differs, which the message says.
        <[u8; KEY_BYTES]>::try_from(bytes)
            .ok()
            .map(Self)
            .ok_or(E2eError::Malformed("an X25519 public key is 32 bytes"))
    }

    /// The raw bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; KEY_BYTES] {
        &self.0
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PublicKey(")?;
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        f.write_str(")")
    }
}

/// Fills `out` from the system's random source, the one keys are made from: a secret of the
/// daemon's own that is no key (a device's token).
///
/// # Errors
/// [`E2eError::Random`] when the system gives no randomness.
pub fn random(out: &mut [u8]) -> Result<(), E2eError> {
    fill_random(out).map_err(E2eError::Random)
}

/// An X25519 key pair. The private half is zeroized on drop, never printed, and leaves only as
/// PKCS #8 for the daemon's identity file.
pub struct KeyPair {
    secret: Zeroizing<[u8; KEY_BYTES]>,
    public: PublicKey,
}

impl KeyPair {
    /// A new key pair from the system's random source.
    ///
    /// # Errors
    /// `Random` when the random source fails.
    pub fn generate() -> Result<Self, E2eError> {
        let mut secret = Zeroizing::new([0; KEY_BYTES]);
        fill_random(&mut secret[..]).map_err(E2eError::Random)?;
        Ok(Self::from_secret(&secret))
    }

    /// The key pair of a raw private key (a test vector's, or one read from disk).
    #[must_use]
    pub fn from_secret(secret: &[u8; KEY_BYTES]) -> Self {
        Self {
            public: PublicKey(public_of(secret)),
            secret: Zeroizing::new(*secret),
        }
    }

    /// The key pair of a private key in PKCS #8, as `pkcs8Of` writes it.
    ///
    /// # Errors
    /// `Malformed` when the bytes are not the fixed X25519 prefix and 32 bytes.
    pub fn from_pkcs8(der: &[u8]) -> Result<Self, E2eError> {
        let raw = der
            .strip_prefix(&PKCS8_PREFIX[..])
            .and_then(|raw| <&[u8; KEY_BYTES]>::try_from(raw).ok())
            .ok_or(E2eError::Malformed("not an X25519 private key in PKCS #8"))?;
        Ok(Self::from_secret(raw))
    }

    /// The private key in PKCS #8, as the daemon keeps its identity on disk.
    #[must_use]
    pub fn to_pkcs8(&self) -> Zeroizing<[u8; PKCS8_BYTES]> {
        let mut der = Zeroizing::new([0; PKCS8_BYTES]);
        let (prefix, raw) = der.split_at_mut(PKCS8_PREFIX.len());
        prefix.copy_from_slice(&PKCS8_PREFIX);
        raw.copy_from_slice(&self.secret[..]);
        der
    }

    /// The public half.
    #[must_use]
    pub const fn public(&self) -> PublicKey {
        self.public
    }

    /// The private half, for snow's builder only.
    pub(crate) fn secret(&self) -> &[u8; KEY_BYTES] {
        &self.secret
    }
}

impl fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyPair")
            .field("public", &self.public)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkcs8_round_trips_and_refuses_anything_else() {
        let pair = KeyPair::from_secret(&[9; KEY_BYTES]);
        let again = KeyPair::from_pkcs8(&pair.to_pkcs8()[..]).unwrap();
        assert_eq!(again.public(), pair.public());
        assert!(KeyPair::from_pkcs8(&pair.to_pkcs8()[1..]).is_err());
        assert!(KeyPair::from_pkcs8(&[0; PKCS8_BYTES]).is_err());
    }

    #[test]
    fn generated_keys_differ_and_never_print_the_secret() {
        let (a, b) = (KeyPair::generate().unwrap(), KeyPair::generate().unwrap());
        assert_ne!(a.public(), b.public());
        assert!(!format!("{a:?}").contains("secret"));
    }
}
