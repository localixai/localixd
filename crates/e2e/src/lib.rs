//! End-to-end encryption between a browser and the daemon over the link, layer 1 and sans-IO
//! (AGENTS.md R2, P1): bytes in, bytes out, no socket and no clock; the one outside thing it
//! touches is the system's random source, through snow's, for new keys and codes. The protocol
//! the browser speaks, held to recorded vectors byte for byte (V4: `tests/vectors.rs` for snow
//! against the Noise vectors, `tests/interop.rs` for this crate against the interop vectors,
//! `tests/fixtures/README.md`):
//!
//! - handshakes ([`ik`], [`xx`]): `Noise_IK_25519_AESGCM_SHA256` to a pinned daemon key, and
//!   `Noise_XXpsk3_25519_AESGCM_SHA256` to pair over a one-time code, by snow, as typestate
//!   (api-typestate, P3): each step consumes its state, and only a finished one gives a
//!   [`Session`], the one way to a [`FrameChannel`];
//! - frames ([`frame`]): ours, `flags(1) || body` sealed with AES-256-GCM under Noise's counter
//!   nonce and a `Rekey()` every 2^20 messages, over the keys of snow's raw split, because snow's
//!   transport refuses a message over 65535 bytes and a frame here carries up to 32 MiB; bodies
//!   of 1 KiB or more go deflate-raw when that is smaller;
//! - the clear header of a stream's first frame and the close codes ([`wire`]);
//! - the daemon's end of a stream's handshake, the shell's decisions between its steps
//!   ([`respond`]);
//! - pairing codes ([`PairingCode`]) and fingerprints ([`Fingerprint`]).
//!
//! Secrets (private keys, split keys, pre-shared keys, codes, PBKDF2 output) are zeroized on drop
//! where this crate holds them; snow's own handshake state (chaining key, hash, ephemerals) is
//! not, which snow 0.10.0 does not offer.

mod cipher;
mod codec;
mod crockford;
mod dh;
mod error;
mod fingerprint;
pub mod frame;
mod handshake;
pub mod ik;
mod keys;
mod pairing;
pub mod respond;
pub mod wire;
pub mod xx;

pub use cipher::{CipherState, TAG_BYTES};
pub use codec::{Body, COMPRESS_FROM, FLAG_DEFLATE};
pub use dh::KEY_BYTES;
pub use error::{E2eError, Failure};
pub use fingerprint::Fingerprint;
pub use frame::{FrameChannel, FrameOptions, MAX_BODY_BYTES, Opener, REKEY_EVERY, Sealer};
pub use handshake::{MAX_HANDSHAKE_MESSAGE, Pattern, Session, Start};
pub use keys::{KeyPair, PKCS8_BYTES, PublicKey, random};
pub use pairing::{
    NAMEPLATE_BYTES, Nameplate, NotAPairingCode, PAIRING_CODE_CHARACTERS, PAIRING_ITERATIONS,
    PAIRING_SALT, PSK_BYTES, PairingCode, PairingKeys, Psk,
};
