//! Where `serve` listens, decided: its flags over `daemon.toml`'s `[listen]` over the defaults,
//! each value with where it came from, and protected mode. A port other machines reach would
//! carry a device's token in plain ws://, so it is listened on only when both an allow list names
//! who may connect and `insecure` accepts the clear text; otherwise the start is refused with the
//! words that say what to add. Pure: the shell reads the plan and binds what it says.

use core::net::IpAddr;
use std::fmt;

use super::allow::{Allow, Allowed};
use super::tcp::Tcp;
use super::{Listen, Origin};

/// What `serve`'s flags say of where it listens, parsed at the command line; each over its key
/// in `[listen]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListenFlags {
    /// `--listen`, over `tcp`.
    pub tcp: Option<Tcp>,
    /// `--allow`, over `allow`.
    pub allow: Option<Vec<Allowed>>,
    /// `--origin`, added to `allowed_origins`.
    pub origins: Vec<Origin>,
    /// `--insecure`, over `insecure`.
    pub insecure: bool,
}

/// Where a value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A flag of `serve`.
    Flag,
    /// `daemon.toml`.
    File,
    /// Both: flags added to the file's (the origins).
    FlagAndFile,
    /// Neither: the default.
    Default,
}

impl Source {
    /// As the start's log says it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flag => "flag",
            Self::File => "daemon.toml",
            Self::FlagAndFile => "flag and daemon.toml",
            Self::Default => "default",
        }
    }

    /// The flag's own or the file's, when given.
    const fn of(flag: bool, file: bool) -> Self {
        match (flag, file) {
            (true, true) => Self::FlagAndFile,
            (true, false) => Self::Flag,
            (false, true) => Self::File,
            (false, false) => Self::Default,
        }
    }

    /// A value one source replaces whole: the flag's when both gave one.
    const fn first(self) -> Self {
        match self {
            Self::FlagAndFile | Self::Flag => Self::Flag,
            Self::File => Self::File,
            Self::Default => Self::Default,
        }
    }
}

/// Where each value of the plan came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sources {
    /// The TCP port.
    pub tcp: Source,
    /// The allow list.
    pub allow: Source,
    /// The pages allowed.
    pub origins: Source,
    /// Plain ws:// accepted.
    pub insecure: Source,
}

/// The TCP port, decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Port {
    /// On this machine only: every peer is this machine.
    Loopback(Tcp),
    /// Reached over a network, by the peers `allow` names and this machine; a token crosses it
    /// in plain ws://, as `insecure` accepted.
    Network {
        /// The port.
        tcp: Tcp,
        /// Who may connect.
        allow: Allow,
    },
}

impl Port {
    /// The address bound.
    #[must_use]
    pub const fn tcp(&self) -> &Tcp {
        match self {
            Self::Loopback(tcp) | Self::Network { tcp, .. } => tcp,
        }
    }

    /// Whether a connection from `peer` may go on to its request; refused ones are closed unread.
    #[must_use]
    pub fn admits(&self, peer: IpAddr) -> bool {
        match self {
            Self::Loopback(_) => peer.to_canonical().is_loopback(),
            Self::Network { allow, .. } => allow.admits(peer),
        }
    }
}

/// Where `serve` listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenPlan {
    /// The Unix socket.
    pub socket: bool,
    /// The TCP port, when one is set.
    pub port: Option<Port>,
    /// Pages, beyond the port's own, that may connect: the file's, then the flags' not among them.
    pub origins: Vec<Origin>,
    /// Where each came from.
    pub from: Sources,
}

/// A port other machines reach, refused at start: protected mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unprotected {
    /// The address refused.
    pub tcp: Tcp,
    /// Where it was set.
    pub from: Source,
    /// Whether an allow list was given.
    pub allow: bool,
    /// Whether plain ws:// was accepted.
    pub insecure: bool,
}

impl fmt::Display for Unprotected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set = match self.from {
            Source::Flag | Source::FlagAndFile => "--listen",
            Source::File | Source::Default => "[listen] tcp in daemon.toml",
        };
        let allow =
            "--allow <ip|cidr,...> (or [listen] allow in daemon.toml) naming who may connect";
        let insecure = "--insecure (or [listen] insecure = true) to accept that";
        let add = match (self.allow, self.insecure) {
            (false, false) => format!("{allow}, and {insecure}"),
            (false, true) => allow.to_owned(),
            (true, false | true) => insecure.to_owned(),
        };
        write!(
            f,
            "{} ({set}) is reached from other machines, and a device's token would cross the \
             network in the clear (plain ws://), so serve does not listen there without an allow \
             list and --insecure: add {add}. A password login that encrypts the connection is \
             coming; until then, a tunnel that ends on 127.0.0.1 keeps the token off the network",
            self.tcp
        )
    }
}

impl std::error::Error for Unprotected {}

impl Listen {
    /// The plan: `flags` over this `[listen]` over the defaults (no TCP port, no allow list, no
    /// plain ws:// over a network).
    ///
    /// # Errors
    /// [`Unprotected`] for a port other machines reach without both an allow list and
    /// `insecure`.
    pub fn decide(&self, flags: &ListenFlags) -> Result<ListenPlan, Unprotected> {
        let tcp = flags.tcp.or(self.tcp);
        let allow = flags.allow.clone().unwrap_or_else(|| self.allow.clone());
        let insecure = flags.insecure || self.insecure;
        let mut origins = self.allowed_origins.clone();
        for origin in &flags.origins {
            if !origins.contains(origin) {
                origins.push(origin.clone());
            }
        }
        let from = Sources {
            tcp: Source::of(flags.tcp.is_some(), self.tcp.is_some()).first(),
            allow: Source::of(flags.allow.is_some(), !self.allow.is_empty()).first(),
            origins: Source::of(!flags.origins.is_empty(), !self.allowed_origins.is_empty()),
            insecure: Source::of(flags.insecure, self.insecure).first(),
        };
        let port = match tcp {
            None => None,
            Some(tcp) if tcp.is_loopback() => Some(Port::Loopback(tcp)),
            Some(tcp) => match (Allow::new(allow), insecure) {
                (Some(allow), true) => Some(Port::Network { tcp, allow }),
                (allow, insecure) => {
                    return Err(Unprotected {
                        tcp,
                        from: from.tcp,
                        allow: allow.is_some(),
                        insecure,
                    });
                }
            },
        };
        Ok(ListenPlan {
            socket: self.socket,
            port,
            origins,
            from,
        })
    }
}
