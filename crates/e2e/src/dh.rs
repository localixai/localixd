//! The crypto snow is given (`CryptoResolver`): its own SHA-256, AES-GCM and random source, and
//! our X25519 in place of its `Dh25519`, for two reasons a vector would not show:
//!
//! - `WebCrypto` refuses an all-zero shared secret (a low-order public key), so the browser's side
//!   fails such a handshake (`key`); snow's X25519 goes on with zeros. This one refuses it too.
//! - snow keeps the private key in a plain array; this one zeroizes it on drop.

use curve25519_dalek::montgomery::MontgomeryPoint;
use snow::Error;
use snow::params::{CipherChoice, DHChoice, HashChoice};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use snow::types::{Cipher, Dh, Hash, Random};
use zeroize::Zeroizing;

/// Bytes of an X25519 key, public or private, and of a shared secret.
pub const KEY_BYTES: usize = 32;

/// snow's default resolver with our X25519.
pub(crate) struct Resolver;

impl CryptoResolver for Resolver {
    fn resolve_rng(&self) -> Option<Box<dyn Random>> {
        DefaultResolver.resolve_rng()
    }

    fn resolve_dh(&self, choice: &DHChoice) -> Option<Box<dyn Dh>> {
        match choice {
            DHChoice::Curve25519 => Some(Box::new(X25519::default())),
            DHChoice::Curve448 => None,
        }
    }

    fn resolve_hash(&self, choice: &HashChoice) -> Option<Box<dyn Hash>> {
        DefaultResolver.resolve_hash(choice)
    }

    fn resolve_cipher(&self, choice: &CipherChoice) -> Option<Box<dyn Cipher>> {
        DefaultResolver.resolve_cipher(choice)
    }
}

/// Fills `out` from the system's random source, the one snow draws ephemerals from.
pub(crate) fn fill_random(out: &mut [u8]) -> Result<(), Error> {
    DefaultResolver
        .resolve_rng()
        .ok_or(Error::Rng)?
        .try_fill_bytes(out)
}

/// The public half of a private key: the base point times the clamped scalar (RFC 7748).
pub(crate) fn public_of(secret: &[u8; KEY_BYTES]) -> [u8; KEY_BYTES] {
    MontgomeryPoint::mul_base_clamped(*secret).to_bytes()
}

/// An X25519 key pair as snow's `Dh`: the private half zeroized on drop.
#[derive(Default)]
struct X25519 {
    secret: Zeroizing<[u8; KEY_BYTES]>,
    public: [u8; KEY_BYTES],
}

impl Dh for X25519 {
    fn name(&self) -> &'static str {
        "25519"
    }

    fn pub_len(&self) -> usize {
        KEY_BYTES
    }

    fn priv_len(&self) -> usize {
        KEY_BYTES
    }

    fn set(&mut self, privkey: &[u8]) {
        // snow passes only keys it checked to be `priv_len` long; anything else leaves no key.
        if let Ok(secret) = <[u8; KEY_BYTES]>::try_from(privkey) {
            *self.secret = secret;
            self.public = public_of(&self.secret);
        }
    }

    fn generate(&mut self, rng: &mut dyn Random) -> Result<(), Error> {
        rng.try_fill_bytes(&mut self.secret[..])?;
        self.public = public_of(&self.secret);
        Ok(())
    }

    fn pubkey(&self) -> &[u8] {
        &self.public
    }

    fn privkey(&self) -> &[u8] {
        &self.secret[..]
    }

    fn dh(&self, pubkey: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let point = pubkey
            .get(..KEY_BYTES)
            .and_then(|bytes| <[u8; KEY_BYTES]>::try_from(bytes).ok())
            .ok_or(Error::Dh)?;
        let shared = Zeroizing::new(MontgomeryPoint(point).mul_clamped(*self.secret));
        // MontgomeryPoint's equality is constant time (subtle's ct_eq).
        if *shared == MontgomeryPoint([0; KEY_BYTES]) {
            return Err(Error::Dh);
        }
        out.get_mut(..KEY_BYTES)
            .ok_or(Error::Dh)?
            .copy_from_slice(shared.as_bytes());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_low_order_public_key_is_refused() {
        let mut ours = X25519::default();
        ours.set(&[7; KEY_BYTES]);
        let mut out = [0; KEY_BYTES];
        // The identity and a point of order 8 (RFC 7748 section 6.1's low-order list).
        for low in [[0_u8; 32], {
            let mut p = [0_u8; 32];
            p[0] = 1;
            p
        }] {
            assert_eq!(ours.dh(&low, &mut out), Err(Error::Dh));
        }
    }

    #[test]
    fn rfc_7748_section_6_1_shared_secret() {
        let hex = |s: &str| -> [u8; 32] {
            let bytes: Vec<u8> = (0..s.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(s.get(at..at + 2).unwrap(), 16).unwrap())
                .collect();
            bytes.try_into().unwrap()
        };
        let mut alice = X25519::default();
        alice.set(&hex(
            "77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a",
        ));
        let bob = hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
        assert_eq!(
            alice.pubkey(),
            hex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")
        );
        let mut out = [0; 32];
        alice.dh(&bob, &mut out).unwrap();
        assert_eq!(
            out,
            hex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742")
        );
    }
}
