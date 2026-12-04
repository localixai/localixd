//! The ACP registry's I/O: where it is read from, the fetch (capped, https, or a `file:` of the
//! person's own), its cache in the daemon's home, and detection driven round by round over
//! `localixd-fs`'s view, every read bounded at 2 s and all of a round at once. What any of it means
//! is `localixd-registry`'s.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use localixd_files::bounded::READ_DEADLINE;
use localixd_fs::view;
use localixd_harness::definition::HarnessDefinition;
use localixd_http::{Client, HttpError};
use localixd_registry::archive::{ICON_FETCH_MAX_BYTES, REGISTRY_MAX_BYTES};
use localixd_registry::cache::{REGISTRY_CACHE_FILE, RegistryCache};
use localixd_registry::entry::Refused;
use localixd_registry::parse::NotAgents;
use localixd_registry::platform::{has_musl_loader, platform_of};
use localixd_registry::{
    Answer, DetectMachine, Detected, Detection, Entry, FileEntry, FileStat, Platform, REGISTRY_URL,
    Read, Snapshot,
};

/// How long one request to the registry, an icon or a build may take, redirects and body
/// included: a build of 256 MiB on a slow line.
const REQUEST_DEADLINE: Duration = Duration::from_secs(300);

/// The most rounds one detection takes; each needs what the one before it read, and a real
/// machine needs six. Past them, what is still asked is taken as unreadable.
const ROUNDS_MAX: usize = 32;

/// Where the registry is read from: `LOCALIXD_REGISTRY_URL`, else the published one. A `file:`
/// address is allowed only when the person gave it.
#[derive(Debug, Clone)]
pub struct Source {
    /// The address.
    pub url: String,
    /// Whether a `file:` address may be read.
    pub allow_file: bool,
    /// The network.
    pub client: Client,
}

impl Source {
    /// The source `env` names.
    #[must_use]
    pub fn from_env(env: &BTreeMap<String, String>) -> Self {
        let given = env.get("LOCALIXD_REGISTRY_URL");
        Self {
            url: given.cloned().unwrap_or_else(|| REGISTRY_URL.to_owned()),
            allow_file: given.is_some(),
            client: Client::new(REQUEST_DEADLINE),
        }
    }
}

/// Why the registry could not be read.
#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    /// The fetch failed.
    #[error(transparent)]
    Fetch(#[from] HttpError),
    /// A `file:` address that cannot be read.
    #[error("{url} does not exist")]
    NoFile {
        /// The address.
        url: String,
    },
    /// Its body is not JSON.
    #[error("{0} is not JSON")]
    NotJson(String),
    /// It is not a list of agents.
    #[error(transparent)]
    NotAgents(#[from] NotAgents),
    /// The cache could not be written.
    #[error("the registry's cache: {0}")]
    Cache(#[from] localixd_fs::builds::Unpacked),
}

/// A `file:` address's path, `%XX` decoded.
fn file_path(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let escaped = (byte == b'%')
            .then(|| path.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(decoded) = escaped {
            out.push(decoded);
            at += 3;
        } else {
            out.push(byte);
            at += 1;
        }
    }
    String::from_utf8(out)
        .ok()
        .filter(|path| path.starts_with('/'))
}

/// The registry's bytes, at most 16 MiB.
async fn registry_bytes(source: &Source) -> Result<Vec<u8>, RegistryError> {
    let local = source.url.starts_with("file:") && source.allow_file;
    let Some(path) = local.then(|| file_path(&source.url)).flatten() else {
        return Ok(source.client.get(&source.url, REGISTRY_MAX_BYTES).await?);
    };
    let read = localixd_fs::bounded(READ_DEADLINE, move || {
        std::fs::read(&path).map_err(|source| localixd_fs::Error::Io {
            op: "read",
            path: path.into(),
            source,
        })
    })
    .await;
    let bytes = read.map_err(|_unreadable| RegistryError::NoFile {
        url: source.url.clone(),
    })?;
    if bytes.len() as u64 > REGISTRY_MAX_BYTES {
        return Err(HttpError::TooLarge {
            url: source.url.clone(),
            limit: REGISTRY_MAX_BYTES,
        }
        .into());
    }
    Ok(bytes)
}

/// The registry's entries, fetched now, with the built-in ones it does not list yet.
///
/// # Errors
/// [`RegistryError`] when it cannot be fetched or read.
pub async fn fetch(source: &Source) -> Result<localixd_registry::Parsed, RegistryError> {
    let bytes = registry_bytes(source).await?;
    let json: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_bad| RegistryError::NotJson(source.url.clone()))?;
    let parsed = localixd_registry::parse_registry(&json)?;
    let extra = localixd_registry::extra::built_in();
    Ok(localixd_registry::extra::enriched(parsed, extra))
}

/// The cache in `home`, or none when there is none, it is damaged or oversized.
#[must_use]
pub fn read_cache(home: &Path) -> Option<RegistryCache> {
    let path = home.join(REGISTRY_CACHE_FILE);
    let size = std::fs::metadata(&path).ok()?.len();
    if size > localixd_registry::archive::CACHE_MAX_BYTES {
        return None;
    }
    RegistryCache::parse(&std::fs::read_to_string(path).ok()?)
}

/// The cache written whole, 0600 (S4).
///
/// # Errors
/// [`RegistryError::Cache`] when it cannot be written.
pub fn write_cache(home: &Path, cache: &RegistryCache) -> Result<(), RegistryError> {
    localixd_fs::builds::replace_private(
        &home.join(REGISTRY_CACHE_FILE),
        cache.print().as_bytes(),
    )?;
    Ok(())
}

/// The registry fetched and kept as the cache, with the icons the last one had for entries
/// whose icon did not move. A failed fetch leaves the old cache.
///
/// # Errors
/// [`RegistryError`] when it cannot be fetched, read or kept.
pub async fn refresh(
    source: &Source,
    home: &Path,
) -> Result<(RegistryCache, Vec<Refused>), RegistryError> {
    let parsed = fetch(source).await?;
    let before = read_cache(home);
    let cache = RegistryCache::refreshed(before.as_ref(), &source.url, now_iso(), parsed.entries);
    write_cache(home, &cache)?;
    Ok((cache, parsed.refused))
}

/// The wall clock as `toISOString` writes it.
fn now_iso() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    localixd_contracts::time::Timestamp::from_unix_millis(millis)
        .map_or_else(String::new, String::from)
}

/// The entry's icon as text, for the caller to check, or why there is none. Only https; a
/// failure costs the icon, never the harness.
pub async fn fetch_icon(source: &Source, entry: &Entry) -> (Option<String>, Option<String>) {
    let Some(icon) = &entry.icon else {
        return (None, None);
    };
    if !icon.starts_with("https://") {
        return (
            None,
            Some("its icon is not on https, so not kept".to_owned()),
        );
    }
    match source.client.get(icon, ICON_FETCH_MAX_BYTES).await {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => (Some(text), None),
            Err(_binary) => (
                None,
                Some("its icon was not fetched: it is not UTF-8".to_owned()),
            ),
        },
        Err(error) => (None, Some(format!("its icon was not fetched: {error}"))),
    }
}

/// This machine's platform, as the registry names it.
#[must_use]
pub fn this_platform() -> Option<Platform> {
    let os = std::env::consts::OS;
    let musl = os == "linux" && {
        let names: Vec<String> = view::list(Path::new("/lib"))
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        has_musl_loader(&names)
    };
    platform_of(os, std::env::consts::ARCH, musl)
}

/// The machine as detection sees it: PATH as a harness would start with it, and the builds
/// `harness add` put in the daemon's home (their real path too) excluded. The rest of the home is
/// looked in: the Node.js and the adapters the daemon installs with npm are found there.
#[must_use]
pub fn machine(home: &Path, env: &BTreeMap<String, String>) -> DetectMachine {
    let builds = home.join("agents");
    let shown = builds.to_string_lossy().into_owned();
    let mut excluded = vec![shown.clone()];
    if let Some(real) = view::real(&builds).map(|real| real.to_string_lossy().into_owned())
        && real != shown
    {
        excluded.push(real);
    }
    DetectMachine {
        path: env.get("PATH").cloned(),
        platform: this_platform(),
        excluded,
    }
}

/// One read made, off the async threads and bounded; past its deadline it is unreadable.
async fn read_one(read: Read) -> (Read, Answer) {
    let asked = read.clone();
    let answered = localixd_fs::bounded(READ_DEADLINE, move || {
        Ok(match &asked {
            Read::List(dir) => Answer::List(
                view::list(Path::new(dir))
                    .into_iter()
                    .map(|entry| FileEntry {
                        name: entry.name,
                        link: entry.link,
                        file: entry.file,
                    })
                    .collect(),
            ),
            Read::Real(path) => Answer::Real(
                view::real(Path::new(path)).map(|real| real.to_string_lossy().into_owned()),
            ),
            Read::Stat(path) => Answer::Stat(view::stat(Path::new(path)).map(|stat| FileStat {
                file: stat.file,
                size: stat.size,
                executable: stat.executable,
            })),
            Read::Head(path, limit) => Answer::Head(view::head(Path::new(path), *limit)),
        })
    })
    .await;
    let answer = answered.unwrap_or_else(|_late| match &read {
        Read::List(_) => Answer::List(Vec::new()),
        Read::Real(_) => Answer::Real(None),
        Read::Stat(_) => Answer::Stat(None),
        Read::Head(..) => Answer::Head(None),
    });
    (read, answer)
}

/// Every entry installed here: each round's reads made all at once, until nothing more is
/// needed. Starts no process and uses no network.
pub async fn detect(entries: &[Entry], machine: &DetectMachine) -> Vec<Detected> {
    let mut snapshot = Snapshot::new();
    let mut rounds = 0usize;
    loop {
        match localixd_registry::detect(entries, machine, &snapshot) {
            Detection::Found(found) => return found,
            Detection::Needs(reads) if rounds >= ROUNDS_MAX => {
                for read in &reads {
                    snapshot.unreadable(read);
                }
            }
            Detection::Needs(reads) => {
                let answers = futures::future::join_all(reads.into_iter().map(read_one)).await;
                for (read, answer) in answers {
                    snapshot.answer(&read, answer);
                }
            }
        }
        rounds = rounds.saturating_add(1);
    }
}

/// The agents found installed here at the start, from the cached registry and with no network:
/// none while there is no cache. Each with the icon the cache holds, as fetched; the sources'
/// merge checks it (S5).
pub async fn detected_at_start(
    home: &Path,
    env: &BTreeMap<String, String>,
) -> Vec<HarnessDefinition> {
    let Some(cache) = read_cache(home) else {
        return Vec::new();
    };
    let found = detect(&cache.entries, &machine(home, env)).await;
    cache
        .with_icons(found)
        .into_iter()
        .map(|harness| harness.definition)
        .collect()
}
