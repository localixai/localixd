//! What a person compares to tell a daemon's key: the first 80 bits of the
//! SHA-256 of its public key, as four groups of four Crockford characters (`localixd identity`).

use std::fmt;

use sha2::{Digest, Sha256};

use crate::crockford::{encode, grouped};
use crate::keys::PublicKey;

/// Characters of a fingerprint: 80 bits.
const CHARACTERS: usize = 16;

/// A key's fingerprint, shown `XXXX-XXXX-XXXX-XXXX`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint([u8; CHARACTERS]);

impl Fingerprint {
    /// The fingerprint of `key`.
    #[must_use]
    pub fn of(key: &PublicKey) -> Self {
        Self(encode(&Sha256::digest(key.as_bytes())))
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        grouped(&self.0, f)
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_80_bits_of_the_sha256_in_four_groups() {
        // SHA-256 of 32 zero bytes begins 66687aadf862bd776c8f.
        let print = Fingerprint::of(&PublicKey::from_bytes([0; 32]));
        assert_eq!(print.to_string(), "CSM7-NBFR-CAYQ-EV4F");
    }
}
