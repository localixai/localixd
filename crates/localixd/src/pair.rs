//! Pairing this machine with the service a person names (one that speaks the link protocol). The
//! browser made the one-time code the service shows for adding a machine and told the service only
//! its nameplate; the daemon derives the same nameplate from the code and trades it once, at
//! `POST <service>/daemon/pair`, for the link's address and its credential. The code's pre-shared
//! key never leaves the machine: the browser proves it holds it when it pairs over the link.
//! Nothing is written here.

use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

/// How long the trade may take.
pub const PAIR_DEADLINE: Duration = Duration::from_secs(15);

/// The most of an answer read: a URL and a token, with room.
const ANSWER_BYTES: u64 = 64 * 1024;

/// Why a pairing did not happen, in the words the person reads.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairError {
    /// No service named.
    #[error("which service? name it with --service <address> or LOCALIXD_SERVICE (https://...)")]
    NoService,
    /// Not an address.
    #[error("{0} is not an address such as https://service.example.com")]
    NotAnAddress(String),
    /// Not https, nor http to this machine.
    #[error("{0}: the service is https://, or http:// to this machine only")]
    Plain(String),
    /// A query or a fragment.
    #[error("{0}: an address with no query or fragment")]
    Query(String),
    /// The request did not reach the service.
    #[error("could not reach {service}: {reason}")]
    Unreachable {
        /// The service.
        service: String,
        /// What the client said.
        reason: String,
    },
    /// 404 `code_unknown`.
    #[error("the service does not know this code: check it, or get a new one")]
    Unknown,
    /// 410 `code_expired`.
    #[error("this code has expired or was used: get a new one from the service")]
    Expired,
    /// 429.
    #[error("too many tries: try again{0}")]
    Limited(String),
    /// Any other refusal.
    #[error("the service refused the code (HTTP {status}{error})")]
    Refused {
        /// The status.
        status: u16,
        /// `, <error>` when the body named one.
        error: String,
    },
    /// A 200 without a usable link.
    #[error("{0}")]
    Unusable(&'static str),
    /// A 200 whose link is not one this daemon dials.
    #[error("{0}")]
    Link(String),
}

/// What the service gave for a nameplate: where to dial, with what credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paired {
    /// The link's address, checked as `daemon.toml` reads it.
    pub url: String,
    /// The link's credential.
    pub token: String,
}

/// The pairing's body: the nameplate and the machine's facts, in this order (`nameplate`,
/// `name`, `hostname`, `version`, `home`): the service's format.
#[derive(Debug, Serialize)]
pub struct PairBody {
    /// The code's nameplate, 32 lower-case hex characters.
    pub nameplate: String,
    /// The machine's name (`--name`, else the name it goes by).
    pub name: String,
    /// Its network host name.
    pub hostname: String,
    /// The daemon's version.
    pub version: String,
    /// The home of the account the daemon runs as.
    pub home: String,
}

/// The service a command pairs with: its option, else `LOCALIXD_SERVICE`; every deployment is
/// self-hosted, so with neither the command refuses.
///
/// # Errors
/// [`PairError::NoService`], or what [`service_base`] says.
pub fn service_of(option: Option<&str>, env_value: Option<&str>) -> Result<String, PairError> {
    service_base(option.or(env_value).ok_or(PairError::NoService)?)
}

/// The service's base address: https, or http to this machine only (the code must not leak),
/// no query or fragment, without a trailing slash.
///
/// # Errors
/// The [`PairError`] naming what is wrong with `text`.
pub fn service_base(text: &str) -> Result<String, PairError> {
    let (scheme, rest) = text
        .split_once("://")
        .filter(|(scheme, rest)| !scheme.is_empty() && !rest.is_empty())
        .ok_or_else(|| PairError::NotAnAddress(text.to_owned()))?;
    let scheme = scheme.to_ascii_lowercase();
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if host.is_empty() || host.contains(char::is_whitespace) {
        return Err(PairError::NotAnAddress(text.to_owned()));
    }
    let host = host.to_ascii_lowercase();
    let plain_here = scheme == "http" && loopback(&host);
    if scheme != "https" && !plain_here {
        return Err(PairError::Plain(text.to_owned()));
    }
    if path.contains(['?', '#']) || host.contains(['?', '#']) {
        return Err(PairError::Query(text.to_owned()));
    }
    Ok(format!("{scheme}://{host}{}", path.trim_end_matches('/')))
}

/// Whether a host (with its port, if any) is this machine.
fn loopback(host: &str) -> bool {
    let name = if host.starts_with('[') {
        host.split_inclusive(']').next().unwrap_or(host)
    } else {
        host.split(':').next().unwrap_or(host)
    };
    let dotted = name.strip_prefix("127.").is_some_and(|rest| {
        let parts: Vec<&str> = rest.split('.').collect();
        parts.len() == 3 && parts.iter().all(|part| part.parse::<u8>().is_ok())
    });
    dotted || name == "localhost" || name == "[::1]"
}

/// Trades a code's nameplate for the link, or says why not. Nothing is written here.
///
/// # Errors
/// [`PairError::Unreachable`] when the service does not answer, the refusal it answered, or
/// [`PairError::Unusable`] for a 200 without a usable link.
pub async fn pair(
    client: &localixd_http::Client,
    service: &str,
    body: &PairBody,
) -> Result<Paired, PairError> {
    let endpoint = format!("{service}/daemon/pair");
    let sent = serde_json::to_vec(body).map_err(|_never| PairError::Unusable("unwritable"))?;
    let (status, answer) = client
        .post_json(&endpoint, &sent, ANSWER_BYTES)
        .await
        .map_err(|error| PairError::Unreachable {
            service: service.to_owned(),
            reason: error.to_string(),
        })?;
    let answer: Value = serde_json::from_slice(&answer).unwrap_or(Value::Null);
    if status != 200 {
        return Err(refusal(status, &answer));
    }
    paired_of(&answer)
}

/// The service's refusal, said plainly.
fn refusal(status: u16, body: &Value) -> PairError {
    let error = body.get("error").and_then(Value::as_str);
    match (status, error) {
        (404, Some("code_unknown")) => PairError::Unknown,
        (410, Some("code_expired")) => PairError::Expired,
        (429, _) => {
            let wait = body.get("retryAfterSeconds").and_then(Value::as_f64);
            PairError::Limited(wait.filter(|wait| *wait > 0.0).map_or_else(
                || " later".to_owned(),
                |wait| format!(" in {} s", wait.ceil()),
            ))
        }
        _ => PairError::Refused {
            status,
            error: error.map_or_else(String::new, |error| format!(", {error}")),
        },
    }
}

/// The 200 answer, checked as strictly as `daemon.toml` would read it.
fn paired_of(body: &Value) -> Result<Paired, PairError> {
    let field = |key: &str| body.get(key).and_then(Value::as_str);
    let (Some(url), Some(token)) = (field("url"), field("token")) else {
        return Err(PairError::Unusable(
            "the service answered without a url and token",
        ));
    };
    // Said as the link's own check says it: `<url>: a link is wss://, or ws:// to this machine`.
    if let Err(error) = localixd_link::LinkUrl::parse(url) {
        return Err(PairError::Link(error.to_string()));
    }
    let printable = token.bytes().all(|byte| (0x21..=0x7e).contains(&byte));
    if !printable || !(16..=4096).contains(&token.len()) {
        return Err(PairError::Unusable("the service gave no usable token"));
    }
    Ok(Paired {
        url: url.to_owned(),
        token: token.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_service_is_https_or_http_to_this_machine() {
        assert_eq!(
            service_base("https://Remote.example.com/").unwrap(),
            "https://remote.example.com"
        );
        assert_eq!(
            service_base("http://127.0.0.1:8080/base//").unwrap(),
            "http://127.0.0.1:8080/base"
        );
        assert!(matches!(
            service_base("http://remote.example.com"),
            Err(PairError::Plain(_))
        ));
        assert!(matches!(
            service_base("https://a.example/?x"),
            Err(PairError::Query(_))
        ));
        assert!(matches!(
            service_base("remote"),
            Err(PairError::NotAnAddress(_))
        ));
        assert_eq!(service_of(None, None), Err(PairError::NoService));
    }

    #[test]
    fn refusals_are_said_in_the_persons_words() {
        let said = |status, body| refusal(status, &body).to_string();
        assert_eq!(
            said(404, json!({"error": "code_unknown"})),
            "the service does not know this code: check it, or get a new one"
        );
        assert_eq!(
            said(429, json!({"retryAfterSeconds": 2.5})),
            "too many tries: try again in 3 s"
        );
        assert_eq!(said(429, json!({})), "too many tries: try again later");
        assert_eq!(
            said(500, json!({"error": "boom"})),
            "the service refused the code (HTTP 500, boom)"
        );
    }

    #[test]
    fn a_200_needs_a_link_and_a_usable_token() {
        let token = "t".repeat(16);
        let good = json!({"url": "wss://r.example/daemon/link", "token": token});
        assert_eq!(paired_of(&good).unwrap().token, token);
        let plain = json!({"url": "ws://r.example/daemon/link", "token": token});
        assert!(paired_of(&plain).is_err());
        let short = json!({"url": "wss://r.example/daemon/link", "token": "short"});
        assert!(paired_of(&short).is_err());
    }
}
