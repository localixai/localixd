//! `[listen] tcp` and `--listen`: the TCP port `serve` listens on, `host:port`. The host is an IP
//! literal (`127.0.0.1`, `[::1]`, `0.0.0.0` or `[::]` for every interface, a LAN address) or
//! `localhost`; never a name to resolve, so where the port is reached from is known from its text.
//! Whether a host other machines reach may be used at all is not decided here but where the
//! settings are decided (`super::decide`, protected mode), so its refusal can name the fix.

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::fmt;

use localixd_harness::text::TextError;
use serde::{Deserialize, Serialize};

/// What a `host:port` takes, in words.
const HOST_PORT: &str = "host:port, the host an IP address (0.0.0.0 or [::] for every interface) \
                         or localhost";

/// The host of the TCP port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    /// `localhost`: this machine, as the system resolves it.
    Localhost,
    /// An IP literal.
    Ip(IpAddr),
}

impl Host {
    /// Whether only this machine reaches it: `localhost`, `127.0.0.0/8` or `::1` (an IPv4-mapped
    /// address read as its IPv4).
    #[must_use]
    pub fn is_loopback(&self) -> bool {
        match self {
            Self::Localhost => true,
            Self::Ip(ip) => ip.to_canonical().is_loopback(),
        }
    }
}

impl fmt::Display for Host {
    /// As a socket is bound to it: without brackets.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Localhost => f.write_str("localhost"),
            Self::Ip(ip) => ip.fmt(f),
        }
    }
}

/// The TCP port: `host:port` (a port of 0 takes a free one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Tcp {
    /// The host.
    pub host: Host,
    /// The port.
    pub port: u16,
}

impl Tcp {
    /// Whether only this machine reaches it.
    #[must_use]
    pub fn is_loopback(&self) -> bool {
        self.host.is_loopback()
    }
}

/// `host` as written before the port's colon: `localhost`, an IPv4 address, or an IPv6 address in
/// brackets.
fn host(text: &str) -> Option<Host> {
    if text == "localhost" {
        return Some(Host::Localhost);
    }
    if let Some(inner) = text
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return inner.parse::<Ipv6Addr>().ok().map(|ip| Host::Ip(ip.into()));
    }
    text.parse::<Ipv4Addr>().ok().map(|ip| Host::Ip(ip.into()))
}

impl TryFrom<String> for Tcp {
    type Error = TextError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let read = text.rsplit_once(':').and_then(|(host_text, port)| {
            let digits = (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit());
            let port = port.parse::<u16>().ok().filter(|_| digits)?;
            Some(Self {
                host: host(host_text)?,
                port,
            })
        });
        read.ok_or(TextError {
            what: HOST_PORT,
            value: text,
        })
    }
}

impl TryFrom<&str> for Tcp {
    type Error = TextError;

    fn try_from(text: &str) -> Result<Self, Self::Error> {
        Self::try_from(text.to_owned())
    }
}

impl fmt::Display for Tcp {
    /// As the file holds it: an IPv6 host in brackets.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.host {
            Host::Ip(IpAddr::V6(ip)) => write!(f, "[{ip}]:{}", self.port),
            Host::Ip(IpAddr::V4(ip)) => write!(f, "{ip}:{}", self.port),
            Host::Localhost => write!(f, "localhost:{}", self.port),
        }
    }
}

impl From<Tcp> for String {
    fn from(tcp: Tcp) -> Self {
        tcp.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tcp(text: &str) -> Result<Tcp, TextError> {
        Tcp::try_from(text)
    }

    #[test]
    fn takes_an_ip_literal_or_localhost_and_prints_it_back() {
        for (text, loopback) in [
            ("127.0.0.1:7787", true),
            ("127.1.2.3:1", true),
            ("localhost:0", true),
            ("[::1]:9", true),
            ("[::ffff:127.0.0.1]:9", true),
            ("0.0.0.0:7787", false),
            ("[::]:7787", false),
            ("192.168.1.5:65535", false),
            ("[fd00::1]:80", false),
        ] {
            let read = tcp(text).unwrap();
            assert_eq!(read.is_loopback(), loopback, "{text}");
            assert_eq!(read.to_string(), text);
        }
    }

    #[test]
    fn refuses_a_name_to_resolve_and_a_broken_address() {
        for bad in [
            "example.com:80",
            "Localhost:80",
            "127.999.0.1:80",
            "::1:80",
            "[127.0.0.1]:80",
            "[::1:80",
            "127.0.0.1:",
            "127.0.0.1:65536",
            "127.0.0.1:x",
            ":7787",
            "127.0.0.1",
        ] {
            let error = tcp(bad).unwrap_err();
            assert!(error.to_string().contains("host:port"), "{bad}: {error}");
        }
    }
}
