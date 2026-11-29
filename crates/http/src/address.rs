//! Which addresses may be fetched, and where a redirect leads. `https://` only, or `http://` to
//! this machine (`localhost`, `127.x.x.x`, `[::1]`: a test's server, a relay of one's own); every
//! hop of a redirect is held to the same rule, and none may leave https once on it.

use ureq::http::Uri;

use crate::HttpError;

/// The most redirects one fetch follows.
pub const REDIRECTS_MAX: usize = 5;

/// An address that may be fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    uri: Uri,
    text: String,
    secure: bool,
}

impl Address {
    /// `text` when it may be fetched.
    ///
    /// # Errors
    /// [`HttpError::NotFetchable`] for any other scheme, or `http` to another machine.
    pub fn parse(text: &str) -> Result<Self, HttpError> {
        let refused = || HttpError::NotFetchable(text.to_owned());
        let uri: Uri = text.parse().map_err(|_bad| refused())?;
        let host = uri.host().ok_or_else(refused)?;
        let secure = match uri.scheme_str() {
            Some("https") => true,
            Some("http") if loopback(host) => false,
            _ => return Err(refused()),
        };
        Ok(Self {
            uri,
            text: text.to_owned(),
            secure,
        })
    }

    /// The address as given.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub(crate) const fn uri(&self) -> &Uri {
        &self.uri
    }

    /// Where a redirect from here to `location` leads: an absolute address, one from this
    /// host (`/path`), or one beside this path.
    ///
    /// # Errors
    /// [`HttpError::LeftHttps`] when it leaves https; [`HttpError::NotFetchable`] when it may
    /// not be fetched at all.
    pub fn redirect(&self, location: &str) -> Result<Self, HttpError> {
        let scheme = self.uri.scheme_str().unwrap_or("https");
        let authority = self
            .uri
            .authority()
            .map_or("", |authority| authority.as_str());
        let absolute = if location.contains("://") {
            location.to_owned()
        } else if let Some(rest) = location.strip_prefix("//") {
            format!("{scheme}://{rest}")
        } else if location.starts_with('/') {
            format!("{scheme}://{authority}{location}")
        } else {
            let path = self.uri.path();
            let folder = path
                .rfind('/')
                .and_then(|at| path.get(..=at))
                .unwrap_or("/");
            format!("{scheme}://{authority}{folder}{location}")
        };
        let next = Self::parse(&absolute)?;
        if self.secure && !next.secure {
            return Err(HttpError::LeftHttps(self.text.clone()));
        }
        Ok(next)
    }
}

/// This machine, as an address names it.
fn loopback(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost")
        || bare == "::1"
        || bare
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|address| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_or_this_machine() {
        assert!(Address::parse("https://cdn.example/registry.json").is_ok());
        assert!(Address::parse("http://127.0.0.1:8080/x").is_ok());
        assert!(Address::parse("http://localhost/x").is_ok());
        assert!(Address::parse("http://[::1]:9/x").is_ok());
        for refused in [
            "http://example.com/x",
            "file:///r.json",
            "ftp://a/b",
            "not a url",
            "/x",
        ] {
            assert_eq!(
                Address::parse(refused),
                Err(HttpError::NotFetchable(refused.to_owned())),
                "{refused}"
            );
        }
    }

    #[test]
    fn a_redirect_is_held_to_the_same_rule_and_never_leaves_https() {
        let from = Address::parse("https://github.example/o/r/releases/download/a.tgz").unwrap();
        let cdn = from
            .redirect("https://objects.example/a.tgz?sig=1")
            .unwrap();
        assert_eq!(cdn.as_str(), "https://objects.example/a.tgz?sig=1");
        assert_eq!(
            from.redirect("/x/b.tgz").unwrap().as_str(),
            "https://github.example/x/b.tgz"
        );
        assert_eq!(
            from.redirect("b.tgz").unwrap().as_str(),
            "https://github.example/o/r/releases/download/b.tgz"
        );
        assert_eq!(
            from.redirect("http://127.0.0.1/a"),
            Err(HttpError::LeftHttps(from.as_str().to_owned()))
        );
        assert!(matches!(
            from.redirect("http://evil.example/a"),
            Err(HttpError::NotFetchable(_))
        ));
        let local = Address::parse("http://127.0.0.1:1/a").unwrap();
        assert!(local.redirect("https://cdn.example/a").is_ok());
    }
}
