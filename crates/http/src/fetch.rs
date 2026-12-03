//! A fetch: the redirects followed hop by hop, the status checked, the body read as it arrives
//! and cut at its cap; a build's bytes hashed as they stream into a file of their own.

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest as _, Sha256, Sha512};
use ureq::Body;
use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::HttpError;
use crate::address::{Address, REDIRECTS_MAX};

/// The digest a download must match, pinned before it starts: a build is never downloaded
/// without one. A build's SHA-256 (the ACP registry's), or an npm tarball's SHA-512 (its
/// integrity).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned(Digest);

/// What a download tells as it goes: the bytes so far and the size the server declared.
pub type Seen = Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Digest {
    Sha256([u8; 32]),
    Sha512([u8; 64]),
}

impl Pinned {
    /// A SHA-256 written as 64 hexadecimal digits, in either case.
    #[must_use]
    pub fn from_hex(hex: &str) -> Option<Self> {
        decode(hex).map(|digest| Self(Digest::Sha256(digest)))
    }

    /// A SHA-512 written as 128 hexadecimal digits, in either case.
    #[must_use]
    pub fn sha512_from_hex(hex: &str) -> Option<Self> {
        decode(hex).map(|digest| Self(Digest::Sha512(digest)))
    }

    /// The digest in lowercase hexadecimal.
    #[must_use]
    pub fn hex(&self) -> String {
        match &self.0 {
            Digest::Sha256(digest) => hex(digest),
            Digest::Sha512(digest) => hex(digest),
        }
    }

    /// The algorithm's name, as an error says it.
    #[must_use]
    pub const fn algorithm(&self) -> &'static str {
        match self.0 {
            Digest::Sha256(_) => "SHA-256",
            Digest::Sha512(_) => "SHA-512",
        }
    }

    fn hasher(&self) -> Hasher {
        match self.0 {
            Digest::Sha256(_) => Hasher::Sha256(Sha256::new()),
            Digest::Sha512(_) => Hasher::Sha512(Sha512::new()),
        }
    }
}

/// `N` bytes written as `2N` hexadecimal digits, in either case.
fn decode<const N: usize>(hex: &str) -> Option<[u8; N]> {
    let bytes = hex.as_bytes();
    if bytes.len() != N.checked_mul(2)? {
        return None;
    }
    let mut digest = [0u8; N];
    for (slot, [high, low]) in digest.iter_mut().zip(bytes.as_chunks::<2>().0) {
        let high = char::from(*high).to_digit(16)?;
        let low = char::from(*low).to_digit(16)?;
        *slot = u8::try_from(high * 16 + low).ok()?;
    }
    Some(digest)
}

/// A download's digest as it streams, of the pinned kind.
enum Hasher {
    Sha256(Sha256),
    Sha512(Sha512),
}

impl Hasher {
    fn update(&mut self, chunk: &[u8]) {
        match self {
            Self::Sha256(hasher) => hasher.update(chunk),
            Self::Sha512(hasher) => hasher.update(chunk),
        }
    }

    fn hex(self) -> String {
        match self {
            Self::Sha256(hasher) => hex(&hasher.finalize()),
            Self::Sha512(hasher) => hex(&hasher.finalize()),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

/// The network, one deadline a request.
#[derive(Debug, Clone)]
pub struct Client {
    agent: ureq::Agent,
}

impl Client {
    /// A client whose every request, redirects and body included, ends within `deadline`. The
    /// proxies of the environment (`HTTPS_PROXY`, `NO_PROXY`) are taken, as any HTTP client on
    /// the machine takes them. A certificate is trusted as the system trusts it, and only so: the
    /// platform's verifier over ring, no roots of our own (root `Cargo.toml`, P6).
    #[must_use]
    pub fn new(deadline: Duration) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_global(Some(deadline))
            .user_agent(concat!("localixd/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Self { agent }
    }

    pub(crate) const fn agent(&self) -> &ureq::Agent {
        &self.agent
    }

    /// The body at `url`, at most `limit` bytes.
    ///
    /// # Errors
    /// [`HttpError`]: an address that may not be fetched, a redirect away from https, a status
    /// that is not success, a body over the cap, a failed connection or the deadline.
    pub async fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, HttpError> {
        let agent = self.agent.clone();
        let url = url.to_owned();
        tokio::task::spawn_blocking(move || {
            let (address, response) = open(&agent, &url)?;
            let mut bytes = Vec::new();
            read_body(response, &address, limit, |chunk| {
                bytes.extend_from_slice(chunk);
                Ok(())
            })
            .map_err(|failure| failure.into_error(&url))?;
            Ok(bytes)
        })
        .await?
    }

    /// The build at `url` written to the new file `to` (mode 0600), at most `limit` bytes, its
    /// digest `pinned`. On any failure, a wrong digest included, `to` is removed.
    ///
    /// # Errors
    /// What [`Client::get`] fails with; [`HttpError::Digest`] when the bytes are not the pinned
    /// build; [`HttpError::Write`] when the file cannot be made or written.
    pub async fn download(
        &self,
        url: &str,
        pinned: &Pinned,
        limit: u64,
        to: &Path,
    ) -> Result<u64, HttpError> {
        self.download_seen(url, pinned, limit, to, Arc::new(|_seen, _total| {}))
            .await
    }

    /// [`Client::download`], telling `seen` the bytes so far and the size the server declared
    /// after each chunk, from the thread that reads them: what a person watching is shown.
    ///
    /// # Errors
    /// What [`Client::download`] fails with.
    pub async fn download_seen(
        &self,
        url: &str,
        pinned: &Pinned,
        limit: u64,
        to: &Path,
        seen: Seen,
    ) -> Result<u64, HttpError> {
        let agent = self.agent.clone();
        let (url, pinned, to) = (url.to_owned(), pinned.clone(), to.to_owned());
        tokio::task::spawn_blocking(move || {
            let written = download(&agent, &url, &pinned, limit, &to, &*seen);
            if written.is_err() {
                // What is left of a refused download is removed; one never made needs nothing.
                let _gone = std::fs::remove_file(&to);
            }
            written
        })
        .await?
    }
}

fn download(
    agent: &ureq::Agent,
    url: &str,
    pinned: &Pinned,
    limit: u64,
    to: &Path,
    seen: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<u64, HttpError> {
    let (address, response) = open(agent, url)?;
    let declared = declared_length(&response);
    let mut so_far = 0u64;
    let failed = |source| HttpError::Write {
        path: to.to_owned(),
        source,
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)
        .map_err(failed)?;
    let mut hasher = pinned.hasher();
    let total = read_body(response, &address, limit, |chunk| {
        hasher.update(chunk);
        file.write_all(chunk)?;
        so_far = so_far.saturating_add(chunk.len() as u64);
        seen(so_far, declared);
        Ok(())
    })
    .map_err(|failure| match failure {
        Failure::Sink(source) => failed(source),
        Failure::Http(error) => error,
        Failure::Read(source) => HttpError::Body {
            url: url.to_owned(),
            source,
        },
    })?;
    file.sync_all().map_err(failed)?;
    let actual = hasher.hex();
    if actual != pinned.hex() {
        return Err(HttpError::Digest {
            url: url.to_owned(),
            algorithm: pinned.algorithm(),
            actual,
            expected: pinned.hex(),
        });
    }
    Ok(total)
}

/// The response at `url`, its redirects followed hop by hop.
fn open(agent: &ureq::Agent, url: &str) -> Result<(Address, Response<Body>), HttpError> {
    let mut address = Address::parse(url)?;
    for _hop in 0..=REDIRECTS_MAX {
        let response =
            agent
                .get(address.uri().clone())
                .call()
                .map_err(|source| HttpError::Transport {
                    url: address.as_str().to_owned(),
                    source: Box::new(source),
                })?;
        let status = response.status();
        if status.is_success() {
            return Ok((address, response));
        }
        let location = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok());
        match location {
            Some(location) if status.is_redirection() => address = address.redirect(location)?,
            Some(_) | None => {
                return Err(HttpError::Status {
                    url: url.to_owned(),
                    status: status.as_u16(),
                });
            }
        }
    }
    Err(HttpError::Redirects(url.to_owned()))
}

/// Why reading a body stopped.
pub(crate) enum Failure {
    Http(HttpError),
    Read(std::io::Error),
    Sink(std::io::Error),
}

impl Failure {
    pub(crate) fn into_error(self, url: &str) -> HttpError {
        match self {
            Self::Http(error) => error,
            Self::Read(source) | Self::Sink(source) => HttpError::Body {
                url: url.to_owned(),
                source,
            },
        }
    }
}

/// The size the server declared for the body, if it did.
fn declared_length(response: &Response<Body>) -> Option<u64> {
    response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
}

/// The body handed to `sink` chunk by chunk, cut off past `limit` (declared or as it comes).
pub(crate) fn read_body(
    response: Response<Body>,
    address: &Address,
    limit: u64,
    mut sink: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> Result<u64, Failure> {
    let too_large = || {
        Failure::Http(HttpError::TooLarge {
            url: address.as_str().to_owned(),
            limit,
        })
    };
    let declared = declared_length(&response);
    if declared.is_some_and(|declared| declared > limit) {
        return Err(too_large());
    }
    let mut reader = response
        .into_body()
        .into_with_config()
        .limit(u64::MAX)
        .reader();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = reader.read(&mut buffer).map_err(Failure::Read)?;
        if read == 0 {
            return Ok(total);
        }
        total = total.saturating_add(read as u64);
        if total > limit {
            return Err(too_large());
        }
        sink(buffer.get(..read).unwrap_or_default()).map_err(Failure::Sink)?;
    }
}
