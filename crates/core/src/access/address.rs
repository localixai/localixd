//! Whether a URL names this machine or its private network by address: a device without `mcp.local`
//! could otherwise have a harness call services listening on loopback for it (S1). The host is read
//! as a browser's URL parser reads it (WHATWG): `\` as `/` in the web's schemes, percent escapes
//! undone, a trailing dot dropped, IPv4 in any form it takes (`2130706433`, `0x7f.1`, `0177.0.0.1`)
//! and IPv6 by its 128 bits, so no spelling of an address gets past. A name that resolves to such
//! an address is not caught here; what cannot be read for sure (no host, a host that is not ASCII,
//! a malformed address) counts as reaching here.

// The address type of `core`, which holds no socket (P1): parsing and bits only.
use core::net::Ipv6Addr;

/// The schemes whose host is read after any run of `/` or `\` (WHATWG "special").
const SPECIAL: [&str; 6] = ["http", "https", "ws", "wss", "ftp", "file"];

/// Whether `url` reaches this machine or its private network.
#[must_use]
pub fn reaches_this_machine(url: &str) -> bool {
    host_of(url).is_none_or(|host| match host {
        Host::Name(name) => name == "localhost" || name.ends_with(".localhost"),
        Host::V4(address) => private_v4(address),
        Host::V6(address) => private_v6(&address),
    })
}

/// A URL's host, as the parser reads it.
#[derive(Debug, PartialEq, Eq)]
enum Host {
    Name(String),
    V4(u32),
    V6(Ipv6Addr),
}

/// The host of `url`; none when it has none or it is not one the parser takes.
fn host_of(url: &str) -> Option<Host> {
    let url: String = url
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let (scheme, rest) = url.split_once(':')?;
    let mut letters = scheme.chars();
    let scheme_ok = letters.next().is_some_and(|c| c.is_ascii_alphabetic())
        && letters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !scheme_ok {
        return None;
    }
    let special = SPECIAL.contains(&scheme.to_ascii_lowercase().as_str());
    let after = if special {
        rest.trim_start_matches(['/', '\\'])
    } else {
        rest.strip_prefix("//")?
    };
    let ends: &[char] = if special {
        &['/', '\\', '?', '#']
    } else {
        &['/', '?', '#']
    };
    let authority = after.split(ends).next().unwrap_or_default();
    let place = authority
        .rsplit_once('@')
        .map_or(authority, |(_, place)| place);
    if let Some(bracketed) = place.strip_prefix('[') {
        let (inner, _port) = bracketed.split_once(']')?;
        return inner.parse::<Ipv6Addr>().ok().map(Host::V6);
    }
    let host = place.split(':').next().unwrap_or_default();
    let host = percent_decoded(host)?.to_ascii_lowercase();
    if host.is_empty() || !host.is_ascii() {
        return None;
    }
    let host = host.strip_suffix('.').unwrap_or(&host).to_owned();
    if ends_in_number(&host) {
        return v4(&host).map(Host::V4);
    }
    Some(Host::Name(host))
}

/// `text` with its `%XX` escapes undone; none when that is not UTF-8.
fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let escaped = (byte == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(decoded) = escaped {
            out.push(decoded);
            at += 3;
        } else {
            out.push(byte);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Whether the host's last label is a number, which makes the whole host an IPv4 address.
fn ends_in_number(host: &str) -> bool {
    let last = host.rsplit('.').next().unwrap_or_default();
    !last.is_empty() && (last.bytes().all(|b| b.is_ascii_digit()) || hex(last).is_some())
}

/// `0x…` read as hex (an empty one is 0).
fn hex(part: &str) -> Option<u64> {
    let digits = part
        .strip_prefix("0x")
        .or_else(|| part.strip_prefix("0X"))?;
    if digits.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(digits, 16).ok()
}

/// One part of an IPv4 address: hex after `0x`, octal after a leading `0`, else decimal.
fn v4_part(part: &str) -> Option<u64> {
    if let Some(value) = hex(part) {
        return Some(value);
    }
    if part.len() > 1
        && let Some(octal) = part.strip_prefix('0')
    {
        return u64::from_str_radix(octal, 8).ok();
    }
    part.parse().ok()
}

/// An IPv4 host in any form the parser takes: one to four parts, the last filling what is left.
fn v4(host: &str) -> Option<u32> {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() > 4 || parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    let numbers: Vec<u64> = parts
        .iter()
        .map(|part| v4_part(part))
        .collect::<Option<_>>()?;
    let (last, first) = numbers.split_last()?;
    if first.iter().any(|number| *number > 255) {
        return None;
    }
    let spare = u32::try_from(4 - first.len()).ok()?;
    if *last >= 256_u64.checked_pow(spare)? {
        return None;
    }
    let mut address = *last;
    for (index, number) in first.iter().enumerate() {
        let shift = u32::try_from(8 * (3 - index)).ok()?;
        address = address.checked_add(number.checked_shl(shift)?)?;
    }
    u32::try_from(address).ok()
}

/// Loopback, this network, private ranges, link-local, carrier-grade NAT.
const fn private_v4(address: u32) -> bool {
    let [a, b, _, _] = address.to_be_bytes();
    matches!(a, 0 | 10 | 127)
        || (a == 169 && b == 254)
        || (a == 172 && b >= 16 && b <= 31)
        || (a == 192 && b == 168)
        || (a == 100 && b >= 64 && b <= 127)
}

/// Loopback and unspecified, IPv4 inside IPv6 however written (compatible `::/96`, mapped
/// `::ffff:…` after any run of zeros, NAT64 `64:ff9b:0::`), unique local (`fc00::/7`) and
/// link-local (`fe80::/10`). Judged by its bits, whatever way the address was written.
fn private_v6(address: &Ipv6Addr) -> bool {
    let s = address.segments();
    let zeros = s.iter().take_while(|segment| **segment == 0).count();
    zeros >= 6
        || (zeros >= 2 && s.get(zeros) == Some(&0xffff))
        || (s[0] == 0x64 && s[1] == 0xff9b && s[2] == 0)
        || (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xffc0) == 0xfe80
}

#[cfg(test)]
mod tests {
    //! An address that reaches this machine or its network, and the spellings a browser's parser
    //! reads as the same address.

    use super::reaches_this_machine;

    #[test]
    fn what_reaches_this_machine_or_its_network_is_refused() {
        for url in [
            "http://localhost:3000/mcp",
            "http://app.localhost/",
            "http://localhost./",
            "http://app.localhost./",
            "http://127.0.0.1/",
            "http://127.1.2.3/",
            "http://2130706433/",
            "http://0.0.0.0/",
            "http://10.1.2.3/",
            "http://172.16.0.1/",
            "http://172.31.255.255/",
            "http://192.168.1.10/",
            "http://169.254.169.254/latest/meta-data",
            "http://100.64.0.1/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::7f00:1]/",
            "http://[::127.0.0.1]/",
            "http://[64:ff9b::7f00:1]/",
            "http://[fd00::1]/",
            "http://[fe80::1]/",
            "http://[febf::1]/",
            "not a url",
            // The same addresses as a browser's parser reads other spellings of them.
            "http://0x7f.1/",
            "http://0177.0.0.1/",
            "http://127.0.0.%31/",
            "HTTP://LOCALHOST/",
            "http:\\\\localhost\\mcp",
            "http://user:pass@127.0.0.1:8080/",
            " http://localhost/ ",
            "http://loc\talhost/",
            "http://[::]/",
            "http://1.2.3.4.5/",
            "http://ｌｏｃａｌｈｏｓｔ/",
            "mailto:me@example.com",
        ] {
            assert!(reaches_this_machine(url), "{url} is refused");
        }
    }

    #[test]
    fn what_reaches_elsewhere_is_not() {
        for url in [
            "https://mcp.example.com/",
            "https://mcp.example.com./",
            "http://fc00.example.com/",
            "http://10.example.com/",
            "http://172.32.0.1/",
            "http://8.8.8.8/",
            "http://[2001:db8::1]/",
            "http://[fec0::1]/",
            "https://user@mcp.example.com:8443/path?x=1#y",
        ] {
            assert!(!reaches_this_machine(url), "{url} is not refused");
        }
    }
}
