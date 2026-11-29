//! What the link is told from outside, parsed once at the edge (api-parse-dont-validate): the
//! service's address, a stream id it names, and `{"open": "<id>"}` on the link.

use std::fmt;

/// Why an address is not a link's.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkUrlError {
    /// Not a URL with a scheme and a host at all.
    #[error("{url}: not a URL")]
    NotUrl {
        /// The address as given.
        url: String,
    },
    /// A URL that would carry the token in the clear across a network, or not a WebSocket one.
    #[error("{url}: a link is wss://, or ws:// to this machine only")]
    InTheClear {
        /// The address as given.
        url: String,
    },
}

/// The link's address: `wss://…`, or `ws://` only to a loopback host (127.x.x.x, `localhost`,
/// `[::1]`), for development and tests. Kept as written; the shell dials it as it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LinkUrl(String);

/// A host taken as this machine's loopback: `127(\.\d{1,3}){3}`, `localhost` or `[::1]`.
fn loopback(host: &str) -> bool {
    if host == "localhost" || host == "[::1]" {
        return true;
    }
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts.first() == Some(&"127")
        && parts
            .iter()
            .all(|part| (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
}

/// The host of `rest` (what follows `scheme://`), lowercased; `None` when there is none.
fn host_of(rest: &str) -> Option<String> {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        host_port.get(..=end)?
    } else {
        host_port.split(':').next().unwrap_or_default()
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

impl LinkUrl {
    /// Takes `url` as a link's address.
    ///
    /// # Errors
    ///
    /// [`LinkUrlError::NotUrl`] for no `scheme://host`; [`LinkUrlError::InTheClear`] for any
    /// scheme but `wss`, or `ws` to a host off this machine.
    pub fn parse(url: &str) -> Result<Self, LinkUrlError> {
        let not_url = || LinkUrlError::NotUrl {
            url: url.to_owned(),
        };
        let (scheme, rest) = url.split_once("://").ok_or_else(not_url)?;
        let host = host_of(rest).ok_or_else(not_url)?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme == "wss" || (scheme == "ws" && loopback(&host)) {
            return Ok(Self(url.to_owned()));
        }
        Err(LinkUrlError::InTheClear {
            url: url.to_owned(),
        })
    }

    /// The address as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `<link url>/<segment>`: where a stream the service asked for, or the spare, is dialled.
    /// The path loses one trailing slash; a query or fragment stays after it (`underLink`).
    #[must_use]
    pub fn under(&self, segment: &str) -> String {
        let scheme_end = self.0.find("://").map_or(0, |at| at + 3);
        let tail = self
            .0
            .get(scheme_end..)
            .and_then(|rest| rest.find(['?', '#']))
            .map_or(self.0.len(), |at| scheme_end + at);
        let (path, after) = self.0.split_at(tail);
        let path = path.strip_suffix('/').unwrap_or(path);
        format!("{path}/{segment}{after}")
    }
}

impl fmt::Display for LinkUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a text is not a stream id.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a stream id")]
pub struct StreamIdError;

/// A stream id the service may name, `^[A-Za-z0-9_-]{8,128}$`: it becomes a path segment, so
/// nothing else is taken; never `spare`, which is five characters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StreamId(String);

impl StreamId {
    /// Takes `text` as a stream id.
    ///
    /// # Errors
    ///
    /// [`StreamIdError`] for a length outside 8..=128 or a character outside `A-Za-z0-9_-`.
    pub fn parse(text: &str) -> Result<Self, StreamIdError> {
        let fits = (8..=128).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if fits {
            Ok(Self(text.to_owned()))
        } else {
            Err(StreamIdError)
        }
    }

    /// The id as the service wrote it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What the service asked on the link: the `open` of a JSON object when it is a string, `None`
/// for anything else (another shape, not JSON).
#[must_use]
pub fn open_request(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    value.get("open")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_never_crosses_a_network_in_the_clear() {
        let err = LinkUrl::parse("ws://api.example/link").unwrap_err();
        assert!(err.to_string().contains("wss://"));
        assert!(err.to_string().starts_with("ws://api.example/link: "));
        assert!(LinkUrl::parse("wss://api.example/link").is_ok());
        for ok in [
            "ws://127.0.0.1:9/link",
            "ws://localhost/link",
            "ws://[::1]:80/",
            "WS://LOCALHOST",
        ] {
            assert!(LinkUrl::parse(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://127.0.0.1/",
            "ws://127.0.0.1.evil/",
            "ws://1270.0.0.1/",
            "ws://user@evil/",
        ] {
            assert!(
                matches!(LinkUrl::parse(bad), Err(LinkUrlError::InTheClear { .. })),
                "{bad}"
            );
        }
        for bad in ["", "wss://", "link", "wss:///path"] {
            assert!(
                matches!(LinkUrl::parse(bad), Err(LinkUrlError::NotUrl { .. })),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_segment_goes_under_the_link() {
        let at = |url: &str| LinkUrl::parse(url).unwrap();
        assert_eq!(at("wss://a/link").under("spare"), "wss://a/link/spare");
        assert_eq!(at("wss://a/link/").under("x"), "wss://a/link/x");
        assert_eq!(at("wss://a").under("x"), "wss://a/x");
        assert_eq!(at("wss://a/link?v=1").under("x"), "wss://a/link/x?v=1");
    }

    #[test]
    fn stream_ids_are_eight_to_128_safe_characters() {
        assert!(StreamId::parse("client-0001").is_ok());
        assert!(StreamId::parse(&"a".repeat(128)).is_ok());
        for bad in ["spare", "../../etc", "abcdefg", "abc def gh", "ünicode-id"] {
            assert!(StreamId::parse(bad).is_err(), "{bad}");
        }
        assert!(StreamId::parse(&"a".repeat(129)).is_err());
    }

    #[test]
    fn only_an_open_with_a_string_is_a_request() {
        assert_eq!(
            open_request(r#"{"open":"client-0001"}"#).as_deref(),
            Some("client-0001")
        );
        assert_eq!(
            open_request(r#"{"open":"x","more":1}"#).as_deref(),
            Some("x")
        );
        for no in [
            r#"{"open":1}"#,
            r#"["open"]"#,
            "null",
            "not json",
            r#""open""#,
            "{}",
        ] {
            assert_eq!(open_request(no), None, "{no}");
        }
    }
}
