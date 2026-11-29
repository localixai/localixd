//! A request's head as the listener reads it: `METHOD target HTTP/1.x`, then its headers; the
//! query decoded as `URLSearchParams` decodes it, the target read by its path as `new URL` reads
//! it.

/// What a request asked: its method, path, query and headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
}

impl Head {
    /// `GET`, `POST`, `OPTIONS`.
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }

    /// The path, without its query.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The first header of `name`, its case ignored.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(each, _)| each.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The first query parameter of `name`, decoded as `URLSearchParams` decodes it.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(each, _)| each == name)
            .map(|(_, value)| value.as_str())
    }

    /// Whether it asks for a WebSocket: `Upgrade: websocket` and a key.
    #[must_use]
    pub fn is_upgrade(&self) -> bool {
        self.header("upgrade")
            .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
            && self.header("sec-websocket-key").is_some()
    }
}

/// `%XX` and `+` decoded, as a query's values are.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let hex = |offset: usize| {
            bytes
                .get(at + offset)
                .and_then(|digit| char::from(*digit).to_digit(16))
        };
        match (byte, hex(1), hex(2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(u8::try_from(high * 16 + low).unwrap_or(b'?'));
                at += 3;
            }
            (b'+', _, _) => {
                out.push(b' ');
                at += 1;
            }
            (other, _, _) => {
                out.push(other);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Reads a head's text: `METHOD target HTTP/1.x`, then `Name: value` lines.
pub(super) fn parse_head(text: &str) -> Option<Head> {
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target, version) = (first.next()?, first.next()?, first.next()?);
    if first.next().is_some() || !version.starts_with("HTTP/1.") || method.is_empty() {
        return None;
    }
    // An absolute form (`http://host/path`) is read by its path, as `new URL` reads it.
    let target = target.split_once("://").map_or(target, |(_, rest)| {
        rest.find('/')
            .map_or("/", |at| rest.get(at..).unwrap_or("/"))
    });
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decoded(name), decoded(value))
        })
        .collect();
    let mut headers = Vec::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let (name, value) = line.split_once(':')?;
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    Some(Head {
        method: method.to_owned(),
        path: path.to_owned(),
        query,
        headers,
    })
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    use super::*;

    #[test]
    fn a_head_is_read_with_its_query_and_headers() {
        let head = parse_head(
            "GET /acp?ticket=a%2Bb+c&x HTTP/1.1\r\nHost: localhost\r\nAuthorization:  Bearer t \r\n",
        )
        .unwrap();
        assert_eq!((head.method(), head.path()), ("GET", "/acp"));
        assert_eq!(head.param("ticket"), Some("a+b c"));
        assert_eq!(head.param("x"), Some(""));
        assert_eq!(head.header("authorization"), Some("Bearer t"));
        assert!(!head.is_upgrade());
        assert!(parse_head("nonsense").is_none());
        let absolute = parse_head("GET http://h:1/ticket?a=1 HTTP/1.1\r\n").unwrap();
        assert_eq!(absolute.path(), "/ticket");
    }
}
