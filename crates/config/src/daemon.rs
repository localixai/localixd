//! `daemon.toml` in the daemon's home: where `localixd serve` listens, the link out, how long a
//! harness process nothing uses keeps running, whether the adapters of the agents on PATH are
//! installed on their own, and whether each agent is asked what it offers before any session. One wire
//! everywhere (ACP over WebSocket); what a client may do is never decided here but by its device in
//! `access.toml`.
//!
//! ```toml
//! [listen]
//! socket = true                 # the Unix socket, for this machine's user (the default)
//! tcp = "127.0.0.1:7787"        # a loopback port too, for browsers; absent: none
//! allowed_origins = ["http://localhost:5173"]  # pages, beyond its own, that may connect
//!
//! [link]                        # a way out, to a service that cannot reach this machine
//! url = "wss://service.example.com/daemon/link"
//!
//! [harnesses]
//! idle_minutes = 10             # a harness process nothing uses is stopped after this long
//! adapters = true               # install the ACP adapter of an agent on PATH (the default)
//! learn = true                  # ask each agent its models, modes and commands (the default)
//! ```
//!
//! The link's credential is `link.token` beside this file, never in it. A link names no device.

use localixd_harness::checked_text;
use localixd_harness::text::{TextError, present};
use localixd_harness::url;
use serde::{Deserialize, Serialize};

use crate::edit::{Doc, Edited, fields_of, fresh};
use crate::error::ConfigError;

/// `^(127(\.\d{1,3}){3}|localhost|\[::1\])$`: a host on this machine, as written.
fn loopback(host: &str) -> bool {
    if host == "localhost" || host == "[::1]" {
        return true;
    }
    let mut parts = host.split('.');
    parts.next() == Some("127")
        && parts.clone().count() == 3
        && parts
            .all(|part| (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
}

/// The loopback port: `host:port` on this machine only, as a token over plain ws:// must not
/// cross a network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Tcp {
    /// The host, without brackets.
    pub hostname: String,
    /// The port.
    pub port: u16,
}

impl TryFrom<String> for Tcp {
    type Error = TextError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let not = |what| TextError {
            what,
            value: text.clone(),
        };
        let (host, port) = text.rsplit_once(':').ok_or_else(|| not("host:port"))?;
        let bracketed = host.starts_with('[')
            && host.ends_with(']')
            && host.len() > 2
            && !host
                .get(1..host.len() - 1)
                .is_some_and(|inner| inner.contains(']'));
        let plain = !host.is_empty() && !host.contains([':', '[', ']']);
        let digits = (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit());
        let port: u16 = match port.parse() {
            Ok(port) if digits && (bracketed || plain) => port,
            _ => return Err(not("host:port")),
        };
        if !loopback(host) {
            return Err(not(
                "a loopback address; reach the daemon from elsewhere through a tunnel that ends \
                 on 127.0.0.1 (or the relay), never plain ws:// over a network",
            ));
        }
        let hostname = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        Ok(Self { hostname, port })
    }
}

impl From<Tcp> for String {
    fn from(tcp: Tcp) -> Self {
        if tcp.hostname.contains(':') {
            format!("[{}]:{}", tcp.hostname, tcp.port)
        } else {
            format!("{}:{}", tcp.hostname, tcp.port)
        }
    }
}

checked_text!(
    /// A page's origin exactly as a browser sends it: `http(s)://`, a host, an optional port.
    Origin,
    "an origin such as http://localhost:5173",
    |text| {
        let lower = text.to_ascii_lowercase();
        let rest = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"));
        rest.is_some_and(|rest| {
            !rest.is_empty()
                && rest.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'.' | b'[' | b']' | b':' | b'-')
                })
        })
    }
);

checked_text!(
    /// A link's address: `wss://`, or `ws://` to this machine only.
    LinkUrl,
    "a wss:// address, or ws:// to this machine",
    |text| url::parse(text)
        .is_some_and(|url| { url.scheme == "wss" || (url.scheme == "ws" && url.host.loopback()) })
);

const fn yes() -> bool {
    true
}

/// `[listen]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listen {
    /// The Unix socket, for this machine's user.
    #[serde(default = "yes")]
    pub socket: bool,
    /// A loopback port too, for browsers.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub tcp: Option<Tcp>,
    /// Pages, beyond its own, that may connect.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_origins: Vec<Origin>,
}

impl Default for Listen {
    fn default() -> Self {
        Self {
            socket: true,
            tcp: None,
            allowed_origins: Vec::new(),
        }
    }
}

/// `[link]`: the way out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// Where the link dials.
    pub url: LinkUrl,
}

/// How long a harness process nothing uses keeps running, in whole minutes: one minute to a week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct IdleMinutes(u32);

impl IdleMinutes {
    /// The longest a person may set: a week (S6, every wait is bounded).
    pub const MOST: u32 = 7 * 24 * 60;

    /// The time in milliseconds, as the core counts it.
    #[must_use]
    pub fn millis(self) -> u64 {
        u64::from(self.0).saturating_mul(60_000)
    }
}

impl TryFrom<u32> for IdleMinutes {
    type Error = TextError;

    fn try_from(minutes: u32) -> Result<Self, Self::Error> {
        if (1..=Self::MOST).contains(&minutes) {
            Ok(Self(minutes))
        } else {
            Err(TextError {
                what: "a number of minutes from 1 to 10080 (a week)",
                value: minutes.to_string(),
            })
        }
    }
}

impl From<IdleMinutes> for u32 {
    fn from(minutes: IdleMinutes) -> Self {
        minutes.0
    }
}

/// `[harnesses]`: how the daemon treats the harness processes it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Harnesses {
    /// How long a process nothing uses keeps running; absent, the daemon's own (ten minutes).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub idle_minutes: Option<IdleMinutes>,
    /// Whether the ACP adapter of an agent found on PATH is installed with npm on its own;
    /// absent, it is.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub adapters: Option<bool>,
    /// Whether each agent that can run here is started once, before any session, to be asked
    /// what a session of it would offer (its models, modes and commands); absent, it is.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub learn: Option<bool>,
}

impl Harnesses {
    /// Whether it says nothing: then it is not written.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.idle_minutes.is_none() && self.adapters.is_none() && self.learn.is_none()
    }
}

/// What `daemon.toml` says; an absent file says the defaults.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DaemonSettings {
    /// Where `serve` listens.
    #[serde(default)]
    pub listen: Listen,
    /// The link out.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub link: Option<Link>,
    /// How the harness processes are treated.
    #[serde(default, skip_serializing_if = "Harnesses::is_empty")]
    pub harnesses: Harnesses,
}

impl DaemonSettings {
    /// Reads `daemon.toml`.
    ///
    /// # Errors
    /// [`ConfigError::Toml`] for text that is not TOML or a key or value the file does not take.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        Ok(toml::from_str(text)?)
    }

    /// The whole file written afresh: `[listen]` with its socket always said, then `[link]`,
    /// then `[harnesses]` when it says anything.
    ///
    /// # Errors
    /// [`ConfigError::Write`], which valid settings never give.
    pub fn print(&self) -> Result<String, ConfigError> {
        let listen = fields_of(&self.listen, &["socket", "tcp", "allowed_origins"])?;
        let mut tables = vec![(vec!["listen".to_owned()], listen)];
        if let Some(link) = &self.link {
            tables.push((vec!["link".to_owned()], fields_of(link, &["url"])?));
        }
        if !self.harnesses.is_empty() {
            let harnesses = fields_of(&self.harnesses, &["idle_minutes", "adapters", "learn"])?;
            tables.push((vec!["harnesses".to_owned()], harnesses));
        }
        Ok(fresh(&tables))
    }

    /// The text of `daemon.toml` with its `[link]` set to `link`, or taken out (`None`), the
    /// rest of the file and its comments kept; written afresh when the edit does not read back as
    /// meant. The text always ends with a line break.
    ///
    /// # Errors
    /// [`ConfigError::Toml`] when `text` is not a valid `daemon.toml`, writing nothing.
    pub fn edit_link(text: &str, link: Option<&Link>) -> Result<Edited<Self>, ConfigError> {
        let before = Self::parse(text)?;
        let meant = Self {
            link: link.cloned(),
            ..before.clone()
        };
        let fields = |link: Option<&Link>| link.map(|link| fields_of(link, &["url"]));
        let (was, now) = (
            fields(before.link.as_ref()).transpose()?,
            fields(link).transpose()?,
        );
        let in_place = Doc::parse(text).ok().and_then(|mut doc| {
            let placed = doc.edit_table(&["link"], was.as_ref(), now.as_ref());
            let edited = doc.text();
            (placed && Self::parse(&edited).is_ok_and(|read| read == meant)).then_some(edited)
        });
        let (mut text, rewritten) = match in_place {
            Some(text) => (text, false),
            None => (meant.print()?, true),
        };
        if !text.ends_with('\n') {
            text.push('\n');
        }
        Ok(Edited {
            text,
            config: meant,
            rewritten,
        })
    }
}
