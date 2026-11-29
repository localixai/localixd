//! Who a request to a listener is, from what it presents, never from its address, and what it is
//! answered: the Unix socket is the device `local`; the TCP port takes a program's `Authorization:
//! Bearer <token>` or a browser's `?ticket=` (traded for its token over `POST /ticket`). A page's
//! `Origin` must be the listener's own or one the person allowed; a request with none is a
//! program's. Each refusal has its own status and words, and is what `access.log` says of it.

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ids::DeviceId;
use localixd_transport::{Head, Response};
use sha2::{Digest as _, Sha256};

use super::tickets::{TICKET_SECONDS, Tickets};
use crate::devices::AccessView;

/// The one path of the wire.
const ACP_PATH: &str = "/acp";

/// Which listener a request came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    /// The Unix socket.
    Socket,
    /// The TCP port, by the port it took.
    Tcp(u16),
}

/// What the gate decides by: the listener, the origins the person allowed, the credentials as
/// the files say now, and the owner's token by its hash.
pub(super) struct Gate<'a> {
    pub(super) way: Way,
    pub(super) allowed: &'a [String],
    pub(super) view: &'a AccessView,
    pub(super) owner: &'a str,
}

/// What a request is answered.
#[derive(Debug)]
pub(super) enum Decision {
    /// Upgraded, as the device of this grant.
    Upgrade(DeviceGrant),
    /// Answered so.
    Answer(Response),
    /// Turned away: answered so, and said in `access.log`.
    Refused {
        /// The answer.
        response: Response,
        /// Its status.
        status: u16,
        /// Its words.
        reason: &'static str,
    },
}

fn refused(status: u16, reason: &'static str, cors: &[(&str, String)]) -> Decision {
    let mut response = Response::text(status, reason);
    for (name, value) in cors {
        response = response.with(name, value);
    }
    Decision::Refused {
        response,
        status,
        reason,
    }
}

/// SHA-256 in hex: how a token is known.
pub(super) fn token_hash(token: &str) -> String {
    crate::devices::encode_hex(Sha256::digest(token.as_bytes()).as_slice())
}

/// `^Bearer\s+(\S+)$`, its case ignored.
fn bearer(head: &Head) -> Option<&str> {
    let header = head.header("authorization")?;
    let scheme = header.get(..6)?;
    let rest = header.get(6..)?;
    if !scheme.eq_ignore_ascii_case("bearer") || !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let token = rest.trim_start();
    (!token.is_empty() && !token.contains(char::is_whitespace)).then_some(token)
}

fn origin_allowed(origin: Option<&str>, way: Way, allowed: &[String]) -> bool {
    let Some(origin) = origin else {
        return true;
    };
    let own = match way {
        Way::Tcp(port) => ["127.0.0.1", "localhost", "[::1]"]
            .iter()
            .any(|host| origin == format!("http://{host}:{port}")),
        Way::Socket => false,
    };
    own || allowed.iter().any(|each| each == origin)
}

/// The headers that let an allowed page of another origin call `POST /ticket`.
fn cors(origin: Option<&str>) -> Vec<(&'static str, String)> {
    let Some(origin) = origin else {
        return Vec::new();
    };
    vec![
        ("access-control-allow-origin", origin.to_owned()),
        ("access-control-allow-methods", "POST".to_owned()),
        ("access-control-allow-headers", "authorization".to_owned()),
        ("access-control-max-age", "600".to_owned()),
        ("vary", "origin".to_owned()),
    ]
}

impl Gate<'_> {
    /// The device behind a bearer token (`byToken`).
    fn by_token(&self, head: &Head) -> Result<DeviceGrant, (u16, &'static str)> {
        let token = bearer(head).ok_or((401, "a bearer token is needed"))?;
        let hash = token_hash(token);
        let device = if hash == self.owner {
            DeviceId::local()
        } else {
            self.view
                .tokens
                .get(&hash)
                .cloned()
                .ok_or((401, "unknown token"))?
        };
        self.view
            .admitted(&device)
            .ok_or((403, "this device may not connect"))
    }

    /// The device behind a WebSocket upgrade: a ticket in the address, else a bearer token.
    fn by_upgrade(
        &self,
        head: &Head,
        tickets: &mut Tickets,
        now: u64,
    ) -> Result<DeviceGrant, (u16, &'static str)> {
        let Some(ticket) = head.param("ticket") else {
            return self.by_token(head);
        };
        let device = tickets
            .redeem(ticket, now)
            .ok_or((401, "unknown, used or expired ticket"))?;
        self.view
            .admitted(&device)
            .ok_or((403, "this device may not connect"))
    }

    /// What `head` is answered, at `now` on the listener's clock; `mint` makes a ticket's
    /// random text.
    pub(super) fn decide(
        &self,
        head: &Head,
        tickets: &mut Tickets,
        now: u64,
        mint: &mut dyn FnMut() -> Option<String>,
    ) -> Decision {
        let origin = head.header("origin");
        if !origin_allowed(origin, self.way, self.allowed) {
            return refused(403, "this origin may not connect", &[]);
        }
        if head.path() == ACP_PATH {
            let verdict = match self.way {
                Way::Socket => self
                    .view
                    .admitted(&DeviceId::local())
                    .ok_or((403, "this device may not connect")),
                Way::Tcp(_) => self.by_upgrade(head, tickets, now),
            };
            return match verdict {
                Err((status, reason)) => refused(status, reason, &[]),
                Ok(_) if !head.is_upgrade() => {
                    Decision::Answer(Response::text(426, "a WebSocket upgrade is needed"))
                }
                Ok(grant) => Decision::Upgrade(grant),
            };
        }
        if head.path() == "/ticket" && matches!(self.way, Way::Tcp(_)) {
            return self.ticket(head, origin, tickets, now, mint);
        }
        Decision::Answer(Response::text(404, "not found"))
    }

    /// `POST /ticket`: the bearer's device, traded for a ticket.
    fn ticket(
        &self,
        head: &Head,
        origin: Option<&str>,
        tickets: &mut Tickets,
        now: u64,
        mint: &mut dyn FnMut() -> Option<String>,
    ) -> Decision {
        let cors = cors(origin);
        let with_cors = |mut response: Response| {
            for (name, value) in &cors {
                response = response.with(name, value);
            }
            response
        };
        if head.method() == "OPTIONS" {
            return Decision::Answer(with_cors(Response::empty(204)));
        }
        if head.method() != "POST" {
            return Decision::Answer(Response::text(405, "POST only").with("allow", "POST"));
        }
        let grant = match self.by_token(head) {
            Ok(grant) => grant,
            Err((status, reason)) => return refused(status, reason, &cors),
        };
        let Some(ticket) = mint() else {
            return Decision::Answer(Response::text(500, "no randomness for a ticket"));
        };
        let body = serde_json::json!({ "ticket": ticket, "expires_in": TICKET_SECONDS });
        tickets.issue(ticket, grant.device, now);
        let response = Response::json(200, body.to_string()).with("cache-control", "no-store");
        Decision::Answer(with_cors(response))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_origin_is_the_listeners_own_or_one_allowed() {
        assert!(origin_allowed(None, Way::Socket, &[]));
        assert!(!origin_allowed(
            Some("http://127.0.0.1:1"),
            Way::Socket,
            &[]
        ));
        assert!(origin_allowed(
            Some("http://localhost:7787"),
            Way::Tcp(7787),
            &[]
        ));
        let allowed = ["http://localhost:5173".to_owned()];
        assert!(origin_allowed(
            Some("http://localhost:5173"),
            Way::Tcp(1),
            &allowed
        ));
        assert!(!origin_allowed(
            Some("https://evil.example"),
            Way::Tcp(1),
            &allowed
        ));
    }
}
