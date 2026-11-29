//! The part of the WHATWG URL parser the configuration needs: whether a text is a URL of a
//! special scheme (`http`, `https`, `ws`, `wss`) and what its scheme and host are, as JavaScript's
//! `new URL()` says them. zod's `url()` and `daemon.toml`'s link check are built on that parser.
//!
//! Exact for every host that is ASCII once its `%` escapes are decoded: credentials, any count of
//! slashes after the scheme, an empty or numeric port, IPv4 in every form the standard reads
//! (`127.1`, `0x7f.0.0.1`), IPv6 (held to the recorded answers in `config/tests/fixtures`).
//! Stricter on one rare form, refused here where a browser reads it: a host outside ASCII, which
//! the standard runs through IDNA (UTS 46) and this does not. A configuration that holds one fails
//! to load, saying so; it is never read as another address.

use core::net::Ipv6Addr;

/// A URL's host, normalised as the standard serialises it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Host {
    /// A domain, lowercased.
    Domain(String),
    /// An IPv4 address, from any of its textual forms.
    V4([u8; 4]),
    /// An IPv6 address.
    V6(Ipv6Addr),
}

impl Host {
    /// Whether this is the machine itself as `daemon.toml` takes it: `127.x.x.x`, `localhost` or
    /// `[::1]`.
    #[must_use]
    pub fn loopback(&self) -> bool {
        match self {
            Self::Domain(name) => name == "localhost",
            Self::V4([first, ..]) => *first == 127,
            Self::V6(address) => *address == Ipv6Addr::LOCALHOST,
        }
    }
}

/// A URL of a special scheme, as far as the configuration reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    /// The scheme, lowercased, without its colon.
    pub scheme: String,
    /// The host.
    pub host: Host,
}

const SPECIAL: [&str; 4] = ["http", "https", "ws", "wss"];

/// Characters no domain holds (the standard's forbidden domain code points, in ASCII).
fn forbidden(byte: u8) -> bool {
    byte <= 0x20
        || byte == 0x7f
        || matches!(
            byte,
            b'#' | b'/'
                | b':'
                | b'<'
                | b'>'
                | b'?'
                | b'@'
                | b'['
                | b'\\'
                | b']'
                | b'^'
                | b'|'
                | b'%'
        )
}

/// `text` as `new URL(text)` reads it, when it is a URL of a special scheme; `None` when the
/// parser refuses it, or its scheme is another.
#[must_use]
pub fn parse(text: &str) -> Option<Url> {
    let trimmed = text.trim_matches(|c: char| c <= ' ');
    let cleaned: String = trimmed
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let (scheme, rest) = cleaned.split_once(':')?;
    let scheme = scheme.to_ascii_lowercase();
    if !SPECIAL.contains(&scheme.as_str()) {
        return None;
    }
    let rest = rest.trim_start_matches(['/', '\\']);
    let end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let authority = rest.get(..end)?;
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, after)| after);
    let host = if let Some(inner) = host_port.strip_prefix('[') {
        let (address, after) = inner.split_once(']')?;
        if !after.is_empty() {
            port_ok(after.strip_prefix(':')?)?;
        }
        Host::V6(address.parse().ok()?)
    } else {
        let (name, port) = host_port.split_once(':').unwrap_or((host_port, ""));
        port_ok(port)?;
        domain_or_v4(name)?
    };
    Some(Url { scheme, host })
}

/// An empty port, or decimal digits up to 65535.
fn port_ok(port: &str) -> Option<()> {
    if port.is_empty() {
        return Some(());
    }
    let digits = port.bytes().all(|byte| byte.is_ascii_digit());
    (digits && port.trim_start_matches('0').len() <= 5 && port.parse::<u32>().ok()? <= 65_535)
        .then_some(())
}

/// `%XX` escapes decoded, a `%` not followed by two hex digits kept as it is.
fn percent_decoded(name: &str) -> Vec<u8> {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        // Two ASCII hex digits exactly (`from_str_radix` alone would take a sign).
        let escaped = (byte == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| core::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(decoded) = escaped {
            out.push(decoded);
            at += 3;
        } else {
            out.push(byte);
            at += 1;
        }
    }
    out
}

fn domain_or_v4(name: &str) -> Option<Host> {
    let decoded = percent_decoded(name);
    if decoded.is_empty() || !decoded.is_ascii() || decoded.iter().copied().any(forbidden) {
        return None;
    }
    let lower = String::from_utf8(decoded).ok()?.to_ascii_lowercase();
    if ends_in_number(&lower) {
        return v4(&lower).map(Host::V4);
    }
    Some(Host::Domain(lower))
}

/// Whether the last label (a trailing dot aside) is a number, so the host must be IPv4.
fn ends_in_number(name: &str) -> bool {
    let mut labels: Vec<&str> = name.split('.').collect();
    if labels.len() > 1 && labels.last().is_some_and(|last| last.is_empty()) {
        labels.pop();
    }
    let Some(last) = labels.last() else {
        return false;
    };
    (!last.is_empty() && last.bytes().all(|byte| byte.is_ascii_digit())) || number(last).is_some()
}

/// One part of an IPv4 address: decimal, `0x` hexadecimal or `0` octal.
fn number(part: &str) -> Option<u64> {
    let (digits, radix) = if let Some(hex) = part.strip_prefix("0x").or(part.strip_prefix("0X")) {
        (hex, 16)
    } else if part.len() > 1 && part.starts_with('0') {
        (part.get(1..)?, 8)
    } else {
        (part, 10)
    };
    if digits.is_empty() {
        return (radix != 10).then_some(0);
    }
    let digits = digits.trim_start_matches('0');
    if digits.len() > 16 {
        return None;
    }
    if digits.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(digits, radix).ok()
}

fn v4(name: &str) -> Option<[u8; 4]> {
    let mut parts: Vec<&str> = name.split('.').collect();
    if parts.len() > 1 && parts.last().is_some_and(|last| last.is_empty()) {
        parts.pop();
    }
    if parts.len() > 4 {
        return None;
    }
    let numbers: Vec<u64> = parts
        .iter()
        .map(|part| number(part))
        .collect::<Option<_>>()?;
    let (last, head) = numbers.split_last()?;
    if head.iter().any(|part| *part > 255) {
        return None;
    }
    let room = 4 - u32::try_from(head.len()).ok()?;
    if *last >= 256_u64.pow(room) {
        return None;
    }
    let mut address = *last;
    for (at, part) in head.iter().enumerate() {
        address += part << (8 * (3 - at));
    }
    u32::try_from(address).ok().map(u32::to_be_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(text: &str) -> Option<Host> {
        parse(text).map(|url| url.host)
    }

    #[test]
    fn reads_what_a_browser_reads() {
        assert_eq!(
            parse("WSS://H/x"),
            Some(Url {
                scheme: "wss".into(),
                host: Host::Domain("h".into())
            })
        );
        assert_eq!(host("wss:host"), Some(Host::Domain("host".into())));
        assert_eq!(host("wss://user:pw@h:/"), Some(Host::Domain("h".into())));
        assert_eq!(host("ws://127.1/"), Some(Host::V4([127, 0, 0, 1])));
        assert_eq!(host("ws://0x7f.0.0.1"), Some(Host::V4([127, 0, 0, 1])));
        assert_eq!(
            host("ws://[0:0::1]:9/"),
            Some(Host::V6(Ipv6Addr::LOCALHOST))
        );
        assert_eq!(host(" https://e.x\t/a "), Some(Host::Domain("e.x".into())));
        assert_eq!(host("wss://a%41/"), Some(Host::Domain("aa".into())));
        assert_eq!(host("ws://127%2e0.0.1/"), Some(Host::V4([127, 0, 0, 1])));
    }

    #[test]
    fn refuses_what_a_browser_refuses() {
        for bad in [
            "wss://",
            "wss://a b/",
            "wss://h:65536/",
            "wss://h:x/",
            "wss://1.2.3.999/",
            "wss://1.2.3.4.5/",
            "wss://[::1/",
            "wss://[::1]x/",
            "ftp://h/",
            "no scheme",
            "wss://a<b/",
            "wss://a%/",
            "wss://a%2fb/",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_loopback_hosts_are_the_machine_itself() {
        for at in [
            "ws://localhost/",
            "ws://LOCALHOST/",
            "ws://127.9.9.9/",
            "ws://[::1]/",
        ] {
            assert!(host(at).is_some_and(|host| host.loopback()), "{at}");
        }
        for away in ["ws://10.0.0.1/", "ws://localhost.example/", "ws://[::2]/"] {
            assert!(!host(away).is_some_and(|host| host.loopback()), "{away}");
        }
    }
}
