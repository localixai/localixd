//! The daemon's identity: one static X25519 key in `identity.key` (0600, PKCS #8 in PEM, S4), made
//! by the first `localixd link`. Browsers pin its public half when they pair and open every stream
//! with it (Noise `IK`), so whoever holds the file is this machine to them: it never leaves the
//! machine, and a lost one is a new machine (browsers pair again). Its fingerprint is what a person
//! compares (`localixd identity`).

use std::path::{Path, PathBuf};

use localixd_e2e::{Fingerprint, KeyPair};

/// The file's name in the daemon's folder.
pub const IDENTITY_FILE: &str = "identity.key";

const BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
const END: &str = "-----END PRIVATE KEY-----";

/// Why the identity could not be read or made.
#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    /// The file is there and is not a key of ours.
    #[error("{} is not an X25519 key of localixd", .0.display())]
    NotAKey(PathBuf),
    /// It could not be read or written.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: std::io::Error,
    },
    /// The system's random source failed.
    #[error("no key could be made: {0}")]
    Random(#[source] localixd_e2e::E2eError),
}

/// Where the identity lives in `home`.
#[must_use]
pub fn path(home: &Path) -> PathBuf {
    home.join(IDENTITY_FILE)
}

/// The identity in `home`, or `None` before the first link. Blocking: callers off the async
/// threads run it on the blocking pool.
///
/// # Errors
/// [`IdentityError::NotAKey`] for a file that is not ours, [`IdentityError::Io`] when it cannot
/// be read.
pub fn read(home: &Path) -> Result<Option<KeyPair>, IdentityError> {
    let file = path(home);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(IdentityError::Io { path: file, source }),
    };
    let body: String = text
        .replace(BEGIN, "")
        .replace(END, "")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let der = base64_decode(&body).ok_or_else(|| IdentityError::NotAKey(file.clone()))?;
    KeyPair::from_pkcs8(&der)
        .map(Some)
        .map_err(|_malformed| IdentityError::NotAKey(file))
}

/// The identity in `home`, made now when there is none yet (the first `localixd link`).
///
/// # Errors
/// What [`read`] says, or [`IdentityError::Io`] when the new file cannot be written.
pub fn ensure(home: &Path) -> Result<KeyPair, IdentityError> {
    if let Some(known) = read(home)? {
        return Ok(known);
    }
    let made = KeyPair::generate().map_err(IdentityError::Random)?;
    let file = path(home);
    localixd_fs::builds::replace_private(&file, pem(&made).as_bytes()).map_err(|error| {
        IdentityError::Io {
            path: file,
            source: std::io::Error::other(error.to_string()),
        }
    })?;
    Ok(made)
}

/// `localixd identity`'s line: the fingerprint, four groups of four (`localixd_e2e`).
#[must_use]
pub fn fingerprint(identity: &KeyPair) -> String {
    Fingerprint::of(&identity.public()).to_string()
}

/// The key as the file holds it: PEM, the base64 in lines of 64 (one line for 48 bytes).
fn pem(identity: &KeyPair) -> String {
    let encoded = base64_encode(&identity.to_pkcs8()[..]);
    let mut text = String::with_capacity(encoded.len() + 64);
    text.push_str(BEGIN);
    text.push('\n');
    for line in encoded.as_bytes().chunks(64) {
        text.push_str(&String::from_utf8_lossy(line));
        text.push('\n');
    }
    text.push_str(END);
    text.push('\n');
    text
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding: a key file is a few dozen bytes, not worth a crate.
fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let at = |i: usize| chunk.get(i).copied().map_or(0, u32::from);
        let triple = (at(0) << 16) | (at(1) << 8) | at(2);
        for (place, shift) in [18_u32, 12, 6, 0].into_iter().enumerate() {
            let sextet = usize::try_from((triple >> shift) & 0x3f).unwrap_or(0);
            if place <= chunk.len() {
                out.push(char::from(ALPHABET.get(sextet).copied().unwrap_or(b'A')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Standard base64 back to bytes; `None` for anything that is not.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let trimmed = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(trimmed.len() * 3 / 4);
    let mut bits: u32 = 0;
    let mut held = 0_u32;
    for byte in trimmed.bytes() {
        let value = ALPHABET.iter().position(|&known| known == byte)?;
        bits = (bits << 6) | u32::try_from(value).ok()?;
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push(u8::try_from((bits >> held) & 0xff).ok()?);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_reads_back_what_it_writes() {
        for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", &[0xff; 48]] {
            assert_eq!(base64_decode(&base64_encode(bytes)).unwrap(), bytes);
        }
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert!(base64_decode("not base64!").is_none());
    }

    #[test]
    fn an_identity_is_made_once_and_read_back_as_it_was() {
        let home = tempfile::tempdir().unwrap();
        assert!(read(home.path()).unwrap().is_none());
        let made = ensure(home.path()).unwrap();
        let again = ensure(home.path()).unwrap();
        assert_eq!(made.public(), again.public());
        let text = std::fs::read_to_string(path(home.path())).unwrap();
        assert!(text.starts_with(BEGIN) && text.ends_with("-----END PRIVATE KEY-----\n"));
        assert_eq!(text.lines().count(), 3, "48 bytes are one line of 64");
        let bits = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(path(home.path())).unwrap().permissions(),
        );
        assert_eq!(bits & 0o777, 0o600);
        assert_eq!(fingerprint(&made).len(), 19);
    }

    #[test]
    fn a_file_that_is_not_a_key_is_said_with_its_path() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(path(home.path()), "-----BEGIN PRIVATE KEY-----\nAAAA\n").unwrap();
        let said = read(home.path()).unwrap_err().to_string();
        assert!(
            said.ends_with("identity.key is not an X25519 key of localixd"),
            "{said}"
        );
    }
}
