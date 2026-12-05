//! `[listen] allow` and `--allow`: who may connect to the TCP port at all, before a request is
//! read. An entry is one address (`10.0.0.5`, `fd00::5`) or a block of them by its prefix
//! (`192.168.1.0/24`, `fd00::/8`), parsed once at the edge (P3); the shell asks
//! [`Allow::admits`] of each peer and decides nothing itself (R3). Addresses are `core::net`'s,
//! values with no socket behind them (P1).

use core::net::IpAddr;
use std::fmt;

use localixd_harness::text::TextError;
use serde::{Deserialize, Serialize};

/// What an entry takes, in words.
const ENTRY: &str =
    "an IP address or a block such as 192.168.1.0/24, its bits past the prefix zero";

/// One address or a block of them: an address and how many of its leading bits a peer must share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Allowed {
    /// The block's first address; every bit past `prefix` is zero.
    address: IpAddr,
    /// How many leading bits count: up to 32 for IPv4, 128 for IPv6.
    prefix: u8,
}

/// The bits of `address` as one number, and how many there are.
fn bits(address: IpAddr) -> (u128, u8) {
    match address {
        IpAddr::V4(ip) => (u128::from(u32::from(ip)), 32),
        IpAddr::V6(ip) => (u128::from(ip), 128),
    }
}

/// The mask of the first `prefix` of `width` bits.
fn mask(prefix: u8, width: u8) -> u128 {
    let full = u128::MAX >> (128 - u32::from(width));
    full.checked_shl(u32::from(width - prefix)).unwrap_or(0) & full
}

impl Allowed {
    /// The block's first address.
    #[must_use]
    pub const fn address(&self) -> IpAddr {
        self.address
    }

    /// How many leading bits a peer must share.
    #[must_use]
    pub const fn prefix(&self) -> u8 {
        self.prefix
    }

    /// Whether `peer` is in the block. A peer of the other family never is; an IPv4 peer seen as
    /// an IPv4-mapped IPv6 address (a socket bound to `[::]`) is read as its IPv4 first.
    #[must_use]
    pub fn contains(&self, peer: IpAddr) -> bool {
        let peer = peer.to_canonical();
        if self.address.is_ipv4() != peer.is_ipv4() {
            return false;
        }
        let (net, width) = bits(self.address);
        let (peer, _) = bits(peer);
        (net ^ peer) & mask(self.prefix, width) == 0
    }
}

impl TryFrom<String> for Allowed {
    type Error = TextError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text.as_str(), None),
        };
        let read = address.parse::<IpAddr>().ok().and_then(|address| {
            let (value, width) = bits(address);
            let prefix = match prefix {
                None => width,
                Some(digits) if (1..=3).contains(&digits.len()) => digits
                    .parse::<u8>()
                    .ok()
                    .filter(|prefix| *prefix <= width)?,
                Some(_) => return None,
            };
            (value & !mask(prefix, width) == 0).then_some(Self { address, prefix })
        });
        read.ok_or(TextError {
            what: ENTRY,
            value: text,
        })
    }
}

impl TryFrom<&str> for Allowed {
    type Error = TextError;

    fn try_from(text: &str) -> Result<Self, Self::Error> {
        Self::try_from(text.to_owned())
    }
}

impl fmt::Display for Allowed {
    /// One address alone, a block with its prefix.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.prefix == bits(self.address).1 {
            self.address.fmt(f)
        } else {
            write!(f, "{}/{}", self.address, self.prefix)
        }
    }
}

impl From<Allowed> for String {
    fn from(allowed: Allowed) -> Self {
        allowed.to_string()
    }
}

/// The peers a port other machines reach lets in, beside this machine: never empty, as such a
/// port is not listened on without one (protected mode, `super::decide`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allow(Vec<Allowed>);

impl Allow {
    /// The list, when it names anyone.
    #[must_use]
    pub fn new(entries: Vec<Allowed>) -> Option<Self> {
        (!entries.is_empty()).then_some(Self(entries))
    }

    /// Its entries, in the order given.
    #[must_use]
    pub fn entries(&self) -> &[Allowed] {
        &self.0
    }

    /// Whether `peer` may connect: this machine always, else an entry that contains it.
    #[must_use]
    pub fn admits(&self, peer: IpAddr) -> bool {
        peer.to_canonical().is_loopback() || self.0.iter().any(|entry| entry.contains(peer))
    }
}

impl fmt::Display for Allow {
    /// Comma separated, as `--allow` takes it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, entry) in self.0.iter().enumerate() {
            if at > 0 {
                f.write_str(",")?;
            }
            entry.fmt(f)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: &str) -> Allowed {
        Allowed::try_from(text).unwrap()
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn an_address_and_a_block_contain_what_they_say() {
        let one = entry("10.0.0.5");
        assert_eq!((one.prefix(), one.to_string()), (32, "10.0.0.5".to_owned()));
        assert!(one.contains(ip("10.0.0.5")));
        assert!(!one.contains(ip("10.0.0.6")));
        let lan = entry("192.168.1.0/24");
        assert!(lan.contains(ip("192.168.1.200")));
        assert!(lan.contains(ip("::ffff:192.168.1.7")));
        assert!(!lan.contains(ip("192.168.2.1")));
        assert!(!lan.contains(ip("fd00::1")));
        let v6 = entry("fd00::/8");
        assert!(v6.contains(ip("fd12:3456::1")));
        assert!(!v6.contains(ip("fe80::1")));
        assert!(!v6.contains(ip("10.0.0.1")));
        assert!(entry("0.0.0.0/0").contains(ip("8.8.8.8")));
        assert!(entry("::/0").contains(ip("2001:db8::1")));
    }

    #[test]
    fn refuses_a_name_a_bad_prefix_and_bits_past_the_prefix() {
        for bad in [
            "",
            "lan",
            "10.0.0.256",
            "10.0.0.0/33",
            "fd00::/129",
            "10.0.0.0/",
            "10.0.0.0/0024",
            "10.0.0.0/-1",
            "192.168.1.5/24",
            "[::1]",
            "10.0.0.0/8/8",
        ] {
            let error = Allowed::try_from(bad).unwrap_err();
            assert!(
                error.to_string().contains("192.168.1.0/24"),
                "{bad}: {error}"
            );
        }
    }

    #[test]
    fn a_list_lets_this_machine_in_always_and_others_by_entry() {
        let allow = Allow::new(vec![entry("10.0.0.5"), entry("fd00::/8")]).unwrap();
        for (peer, admitted) in [
            ("127.0.0.1", true),
            ("127.8.8.8", true),
            ("::1", true),
            ("::ffff:127.0.0.1", true),
            ("10.0.0.5", true),
            ("::ffff:10.0.0.5", true),
            ("fd00::9", true),
            ("10.0.0.6", false),
            ("192.168.1.1", false),
        ] {
            assert_eq!(allow.admits(ip(peer)), admitted, "{peer}");
        }
        assert_eq!(allow.to_string(), "10.0.0.5,fd00::/8");
        assert_eq!(Allow::new(Vec::new()), None);
    }
}
