//! The daemon's two logs. Its own log: each core log line as one JSON object (`{at, level, event,
//! ...fields}`), at or above the level `LOCALIXD_LOG` names (`debug`, `info`, `warn`, the default,
//! or `off`), on stderr or, when `LOCALIXD_LOG_FILE` names one, in that file; stdout stays the
//! protocol's. And `access.log`, which a running `serve` keeps ([`Logger::with_access_log`],
//! [`crate::access_log`]). Both files are bounded (`localixd_fs::append`: moved aside once past 5
//! MB) and private (0600). A field named like a secret is written `[redacted]`, and a bearer token
//! or a token in a URL inside any text is cut out (S7, S8). A log that cannot be written never
//! stops anything.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use localixd_contracts::time::Timestamp;
use localixd_core::{Level, Log};
use localixd_fs::append::{Appender, LOG_FILE_BYTES};

use crate::access_log::{ACCESS_LOG, AccessEvent};

/// Writes log lines at or above a level, and access events when it keeps `access.log`; copied
/// into every task that logs. Its files live as long as the process (made once, at start).
#[derive(Debug, Clone, Copy)]
pub struct Logger {
    /// The least a line must matter to be written; none for `off`.
    most: Option<Level>,
    /// The log's file; none for stderr.
    file: Option<&'static Appender>,
    /// `access.log`, kept by `serve` alone.
    access: Option<&'static Appender>,
}

/// A file made once for the life of the process, shared by every copy of the logger.
fn kept(path: PathBuf) -> &'static Appender {
    Box::leak(Box::new(Appender::new(path, LOG_FILE_BYTES)))
}

/// The wall clock now; none for a clock past the year 9999, when a line goes without it.
fn now() -> Option<Timestamp> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    Timestamp::from_unix_millis(millis)
}

impl Logger {
    /// A logger on stderr for the level `LOCALIXD_LOG` names: `debug`, `info`, `warn` (the
    /// default), `off`.
    #[must_use]
    pub fn from_env(level: Option<&str>) -> Self {
        let most = match level {
            Some("off") => None,
            Some("debug") => Some(Level::Debug),
            Some("info") => Some(Level::Info),
            Some(_) | None => Some(Level::Warn),
        };
        Self {
            most,
            file: None,
            access: None,
        }
    }

    /// The daemon's logger from its environment: `LOCALIXD_LOG`'s level, in the file
    /// `LOCALIXD_LOG_FILE` names when it names one.
    #[must_use]
    pub fn from_settings(env: &BTreeMap<String, String>) -> Self {
        let file = env
            .get("LOCALIXD_LOG_FILE")
            .filter(|path| !path.is_empty())
            .map(|path| kept(PathBuf::from(path)));
        Self {
            file,
            ..Self::from_env(env.get("LOCALIXD_LOG").map(String::as_str))
        }
    }

    /// The same logger, keeping `access.log` in the daemon's folder `home` too.
    #[must_use]
    pub fn with_access_log(self, home: &std::path::Path) -> Self {
        Self {
            access: Some(kept(home.join(ACCESS_LOG))),
            ..self
        }
    }

    fn put(&self, line: &str) {
        match self.file {
            // A full disk or a folder gone: the line is lost, the daemon goes on.
            Some(file) => drop(file.append(line.as_bytes())),
            None => drop(std::io::stderr().write_all(line.as_bytes())),
        }
    }

    /// Writes one line, if its level is wanted.
    pub fn write(&self, log: &Log) {
        if self.most.is_none_or(|most| log.level > most) {
            return;
        }
        let mut line = serde_json::Map::new();
        if let Some(at) = now() {
            line.insert("at".into(), at.as_str().into());
        }
        line.insert("level".into(), level_name(log.level).into());
        line.insert("event".into(), log.event.into());
        for (key, value) in &log.fields {
            line.insert((*key).to_owned(), redact(key, value).into());
        }
        let mut text = serde_json::Value::Object(line).to_string();
        text.push('\n');
        self.put(&text);
    }

    /// Appends an access event to `access.log`, when this logger keeps it.
    pub fn access(&self, event: &AccessEvent) {
        if let (Some(access), Some(at)) = (self.access, now()) {
            drop(access.append(event.line(&at).as_bytes()));
        }
    }
}

const fn level_name(level: Level) -> &'static str {
    match level {
        Level::Warn => "warn",
        Level::Info => "info",
        Level::Debug => "debug",
    }
}

/// Names whose values the log never writes.
const SECRET_NAMES: [&str; 10] = [
    "token",
    "authorization",
    "authorisation",
    "credential",
    "cookie",
    "ticket",
    "secret",
    "password",
    "apikey",
    "api_key",
];

/// A field's value as the log writes it: `[redacted]` for a name like a secret's, else the text
/// with every bearer credential and `token=`, `ticket=`, `key=` value cut out.
fn redact(name: &str, value: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if SECRET_NAMES.iter().any(|secret| lower.contains(secret)) || lower.contains("api-key") {
        return "[redacted]".to_owned();
    }
    redact_text(value)
}

/// Whether a character ends a secret.
type Ends = fn(char) -> bool;

/// Where a secret starts after `at`, and the byte that ends it, if `text[at..]` begins one.
fn secret_at(text: &str, at: usize) -> Option<(usize, Ends)> {
    let rest = text.get(at..)?;
    let head = rest.get(..7).map(str::to_ascii_lowercase);
    if head.as_deref() == Some("bearer ") || head.as_deref() == Some("bearer\t") {
        let spaces = rest
            .get(6..)?
            .chars()
            .take_while(|ch| ch.is_whitespace())
            .map(char::len_utf8)
            .sum::<usize>();
        let ends: Ends = |ch| ch.is_whitespace() || "\"',;".contains(ch);
        return Some((at + 6 + spaces, ends));
    }
    for query in ["token=", "ticket=", "key="] {
        let head = rest.get(..query.len()).map(str::to_ascii_lowercase);
        if head.as_deref() == Some(query) {
            let ends: Ends = |ch| ch.is_whitespace() || "&\"'".contains(ch);
            return Some((at + query.len(), ends));
        }
    }
    None
}

fn redact_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(ch) = text.get(at..).and_then(|rest| rest.chars().next()) {
        if let Some((start, ends)) = secret_at(text, at) {
            let len = text
                .get(start..)
                .unwrap_or_default()
                .chars()
                .take_while(|ch| !ends(*ch))
                .map(char::len_utf8)
                .sum::<usize>();
            if len > 0 {
                out.push_str(text.get(at..start).unwrap_or_default());
                out.push_str("[redacted]");
                at = start + len;
                continue;
            }
        }
        out.push(ch);
        at += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_never_written() {
        assert_eq!(redact("linkToken", "lxd_abc"), "[redacted]");
        assert_eq!(redact("Authorization", "Bearer x"), "[redacted]");
        assert_eq!(
            redact("error", "refused: Bearer abc.def, then"),
            "refused: Bearer [redacted], then"
        );
        assert_eq!(
            redact("url", "wss://h/daemon/link?ticket=t1&x=2 token=zz"),
            "wss://h/daemon/link?ticket=[redacted]&x=2 token=[redacted]"
        );
        assert_eq!(redact("path", "/home/a/b"), "/home/a/b");
    }
}
