//! The link's files in the daemon's folder: `[link]` in `daemon.toml` and its credential in
//! `link.token`, the invite `localixd link` leaves in `link.invite`, and `link.status.json`, which
//! `serve` writes and never reads back. Each read or write here is blocking and small: the keeper
//! runs them on the blocking pool, one at a time, so status writes land in the order they were
//! made.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use localixd_config::daemon::DaemonSettings;
use localixd_contracts::time::Timestamp;
use localixd_link::LinkUrl;

/// `daemon.toml`.
pub(crate) const DAEMON_TOML: &str = "daemon.toml";
/// The link's credential.
pub(crate) const LINK_TOKEN: &str = "link.token";
/// What `localixd link` leaves for a `serve` it could not reach.
pub(crate) const LINK_INVITE: &str = "link.invite";
/// How the running daemon's link fares.
pub(crate) const LINK_STATUS: &str = "link.status.json";

/// The link the files ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wanted {
    /// Where it dials, checked.
    pub url: LinkUrl,
    /// The address as the file has it, for the status file.
    pub written: String,
    /// The credential.
    pub token: String,
}

/// What the files say of the link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Read {
    /// No `[link]`.
    Off,
    /// `[link]` with no credential: no link to dial.
    NoToken,
    /// A link to keep up.
    Wanted(Wanted),
}

/// The text of a file, or `None` when it is not there.
fn optional(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// What `daemon.toml` and `link.token` ask for now.
pub(super) fn read(home: &Path) -> Result<Read, String> {
    let settings = home.join(DAEMON_TOML);
    let text = optional(&settings)?.unwrap_or_default();
    let parsed =
        DaemonSettings::parse(&text).map_err(|error| format!("{}: {error}", settings.display()))?;
    let Some(link) = parsed.link else {
        return Ok(Read::Off);
    };
    let token = optional(&home.join(LINK_TOKEN))?.map(|token| token.trim().to_owned());
    let Some(token) = token.filter(|token| !token.is_empty()) else {
        return Ok(Read::NoToken);
    };
    let written = link.url.as_str().to_owned();
    let url = LinkUrl::parse(&written).map_err(|error| error.to_string())?;
    Ok(Read::Wanted(Wanted {
        url,
        written,
        token,
    }))
}

/// The start's refusal of a `[link]` with no credential, in the words the person reads.
pub(super) fn missing_token(home: &Path) -> String {
    format!(
        "daemon.toml names a connection, but {} is empty",
        home.join(LINK_TOKEN).display()
    )
}

/// Takes `link.invite` when there is one: its text, the file removed whatever it says.
pub(super) fn take_invite(home: &Path) -> Result<Option<String>, String> {
    let path = home.join(LINK_INVITE);
    let Some(text) = optional(&path)? else {
        return Ok(None);
    };
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(Some(text)),
        // Taken by another reader between the two calls: nothing is left to take.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// Writes the status file whole (0600, renamed into place).
pub(super) fn write_status(path: &Path, text: &str) -> Result<(), String> {
    localixd_fs::builds::replace_private(path, text.as_bytes()).map_err(|error| error.to_string())
}

/// The host (and port) of an address, as `new URL(url).host` says it.
pub(crate) fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// Milliseconds since the epoch now.
pub(crate) fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The moment now as the status file says it; `None` only past the year 9999.
pub(super) fn wall() -> Option<Timestamp> {
    Timestamp::from_unix_millis(unix_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_with_no_credential_is_none_to_dial() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(read(home.path()).unwrap(), Read::Off);
        let toml = "[link]\nurl = \"wss://r.example/daemon/link\"\n";
        std::fs::write(home.path().join(DAEMON_TOML), toml).unwrap();
        assert_eq!(read(home.path()).unwrap(), Read::NoToken);
        std::fs::write(home.path().join(LINK_TOKEN), "  \n").unwrap();
        assert_eq!(read(home.path()).unwrap(), Read::NoToken);
        std::fs::write(home.path().join(LINK_TOKEN), "secret-token-0123\n").unwrap();
        let Read::Wanted(wanted) = read(home.path()).unwrap() else {
            panic!("a link is wanted");
        };
        assert_eq!(wanted.token, "secret-token-0123");
        assert_eq!(wanted.written, "wss://r.example/daemon/link");
    }

    #[test]
    fn an_invite_is_taken_once() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(take_invite(home.path()).unwrap(), None);
        std::fs::write(home.path().join(LINK_INVITE), "{}").unwrap();
        assert_eq!(take_invite(home.path()).unwrap().as_deref(), Some("{}"));
        assert_eq!(take_invite(home.path()).unwrap(), None);
    }
}
