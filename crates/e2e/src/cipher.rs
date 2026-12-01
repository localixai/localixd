//! Noise's `CipherState` for `AESGCM`: a key and a 64-bit counter. A message's
//! nonce is 32 zero bits and the counter as a 64-bit big-endian number; `Rekey()` takes the first
//! 32 bytes of zeros encrypted under the reserved nonce 2^64 - 1 and keeps the counter. A failed
//! decryption still spends its nonce: every caller treats a failure as the end of its direction.

use aes::Aes256;
use aes_gcm::aead::consts::U12;
use aes_gcm::{AeadInOut, AesGcm, Key, KeyInit, Nonce, Tag};
use zeroize::Zeroizing;

use crate::dh::KEY_BYTES;
use crate::error::E2eError;

/// Bytes of AES-GCM's tag, after every sealed frame.
pub const TAG_BYTES: usize = 16;

/// The nonce `Rekey()` uses; Noise reserves it, so no message may.
const REKEY_NONCE: u64 = u64::MAX;

/// AES-256-GCM with a 96-bit nonce; the key schedule is zeroized on drop (aes's `zeroize`).
type Aead = AesGcm<Aes256, U12>;

/// A 32-byte key as the AEAD takes it, borrowed: no copy of the key is made.
fn key_of(key: &[u8; KEY_BYTES]) -> &Key<Aead> {
    key.into()
}

/// AESGCM's nonce in Noise: 32 zero bits, then the counter, big-endian.
fn nonce_of(n: u64) -> Nonce<U12> {
    let mut nonce = [0; 12];
    nonce[4..].copy_from_slice(&n.to_be_bytes());
    nonce.into()
}

/// One direction of a finished handshake: its key and the nonce the next message takes.
pub struct CipherState {
    aead: Aead,
    next: u64,
}

impl CipherState {
    /// Noise's `InitializeKey(k)`: a key from `Split()`, the counter at zero. Outside the
    /// vectors only a finished handshake (`Session`) makes one.
    #[must_use]
    pub fn new(key: &[u8; KEY_BYTES]) -> Self {
        Self {
            aead: Aead::new(key_of(key)),
            next: 0,
        }
    }

    /// The nonce the next message will take.
    #[must_use]
    pub const fn nonce(&self) -> u64 {
        self.next
    }

    /// Seals `buffer` in place under the next nonce and appends the tag.
    ///
    /// # Errors
    /// `Exhausted` when the counter reached 2^64 - 1; `TooLarge` past AES-GCM's own bound.
    pub fn encrypt(&mut self, buffer: &mut Vec<u8>) -> Result<(), E2eError> {
        let nonce = nonce_of(self.take()?);
        let tag = self
            .aead
            .encrypt_inout_detached(&nonce, &[], buffer.as_mut_slice().into())
            .map_err(|aes_gcm::Error| E2eError::TooLarge("a message is past AES-GCM's bound"))?;
        buffer.extend_from_slice(&tag);
        Ok(())
    }

    /// Opens `buffer` (ciphertext and tag) in place under the next nonce, leaving the plaintext.
    ///
    /// # Errors
    /// `Exhausted` as for `encrypt`; `Malformed` when shorter than a tag; `Decrypt` when the tag
    /// does not verify: tampered, out of order, or sealed under another key.
    pub fn decrypt(&mut self, buffer: &mut Vec<u8>) -> Result<(), E2eError> {
        let nonce = nonce_of(self.take()?);
        let body = buffer
            .len()
            .checked_sub(TAG_BYTES)
            .ok_or(E2eError::Malformed("a frame is shorter than its tag"))?;
        let (sealed, tag) = buffer.split_at_mut(body);
        let tag =
            Tag::try_from(&*tag).map_err(|_short| E2eError::Malformed("a tag is not 16 bytes"))?;
        self.aead
            .decrypt_inout_detached(&nonce, &[], sealed.into(), &tag)
            .map_err(|aes_gcm::Error| E2eError::Decrypt)?;
        buffer.truncate(body);
        Ok(())
    }

    /// Noise's `Rekey()`: the next key is the first 32 bytes of zeros sealed under nonce 2^64 - 1.
    ///
    /// # Errors
    /// `TooLarge` if AES-GCM refused 32 bytes, which it refuses only past 2^36.
    pub fn rekey(&mut self) -> Result<(), E2eError> {
        let mut key = Zeroizing::new([0_u8; KEY_BYTES]);
        self.aead
            .encrypt_inout_detached(&nonce_of(REKEY_NONCE), &[], key.as_mut_slice().into())
            .map_err(|aes_gcm::Error| E2eError::TooLarge("a rekey is past AES-GCM's bound"))?;
        self.aead = Aead::new(key_of(&key));
        Ok(())
    }

    fn take(&mut self) -> Result<u64, E2eError> {
        if self.next == REKEY_NONCE {
            return Err(E2eError::Exhausted);
        }
        let n = self.next;
        self.next = n + 1;
        Ok(n)
    }
}

impl std::fmt::Debug for CipherState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CipherState")
            .field("nonce", &self.next)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nonce_is_four_zero_bytes_and_the_counter_big_endian() {
        assert_eq!(
            nonce_of(0x0102_0304_0506_0708).as_slice(),
            [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
        );
    }

    #[test]
    fn rekey_is_zeros_sealed_under_the_last_nonce_as_built_by_hand() {
        let key = [3; KEY_BYTES];
        let mut by_hand = Zeroizing::new([0_u8; KEY_BYTES]);
        Aead::new(key_of(&key))
            .encrypt_inout_detached(&nonce_of(u64::MAX), &[], by_hand.as_mut_slice().into())
            .unwrap();
        let mut rekeyed = CipherState::new(&key);
        rekeyed.rekey().unwrap();
        let mut expected = CipherState::new(&by_hand);
        let (mut a, mut b) = (b"same".to_vec(), b"same".to_vec());
        rekeyed.encrypt(&mut a).unwrap();
        expected.encrypt(&mut b).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn the_last_nonce_is_never_taken() {
        let mut cipher = CipherState::new(&[1; KEY_BYTES]);
        cipher.next = u64::MAX - 1;
        cipher.encrypt(&mut Vec::new()).unwrap();
        assert!(matches!(
            cipher.encrypt(&mut Vec::new()),
            Err(E2eError::Exhausted)
        ));
    }
}
