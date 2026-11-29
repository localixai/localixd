//! The plain HTTP of the fake relay: a request's head read off the socket, the answers it gives
//! before any upgrade, and the `localix-machine` report checked as the api checks it
//! (site/content/docs/link.md, "The link socket").

use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpStream;

/// The most a request's head may take: the api's report alone is at most 8 KiB.
const MOST_HEAD_BYTES: usize = 64 * 1024;

/// A request's first line and headers (names lower-cased), and what of its body came with them.
#[derive(Debug)]
pub(super) struct Head {
    pub(super) method: String,
    pub(super) path: String,
    headers: Vec<(String, String)>,
    pub(super) rest: Vec<u8>,
}

impl Head {
    /// Reads a head off `socket`, up to its blank line.
    pub(super) fn read(socket: &mut TcpStream) -> Option<Self> {
        let mut bytes = Vec::with_capacity(1024);
        let mut chunk = [0_u8; 1024];
        let end = loop {
            if let Some(end) = bytes.windows(4).position(|four| four == b"\r\n\r\n") {
                break end;
            }
            if bytes.len() > MOST_HEAD_BYTES {
                return None;
            }
            let read = socket.read(&mut chunk).ok()?;
            if read == 0 {
                return None;
            }
            bytes.extend_from_slice(&chunk[..read]);
        };
        let text = String::from_utf8(bytes[..end].to_vec()).ok()?;
        let rest = bytes[end + 4..].to_vec();
        let mut lines = text.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let method = first.next()?.to_owned();
        let path = first.next()?.to_owned();
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        Some(Self {
            method,
            path,
            headers,
            rest,
        })
    }

    /// A header's value, by its lower-case name.
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
    }

    /// The body, `content-length` bytes of it.
    pub(super) fn body(&self, socket: &mut TcpStream) -> Option<Vec<u8>> {
        let length: usize = self.header("content-length")?.parse().ok()?;
        let mut body = self.rest.clone();
        while body.len() < length {
            let mut chunk = vec![0_u8; length - body.len()];
            let read = socket.read(&mut chunk).ok()?;
            if read == 0 {
                return None;
            }
            body.extend_from_slice(&chunk[..read]);
        }
        body.truncate(length);
        Some(body)
    }
}

/// Answers a plain HTTP request and ends the connection.
pub(super) fn answer(socket: &mut TcpStream, status: u16, body: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Refused",
    };
    let text = format!(
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    // A daemon that left before its answer has nothing to hear.
    let _gone = socket
        .write_all(text.as_bytes())
        .and_then(|()| socket.flush());
}

/// Answers an upgrade with 101 for the client's `sec-websocket-key`.
pub(super) fn switch(socket: &mut TcpStream, head: &Head) -> bool {
    let Some(key) = head.header("sec-websocket-key") else {
        answer(socket, 400, "");
        return false;
    };
    let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
    let text = format!(
        "HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: {accept}\r\n\r\n"
    );
    socket
        .write_all(text.as_bytes())
        .and_then(|()| socket.flush())
        .is_ok()
}

/// The machine's facts from a `localix-machine` header: base64url JSON with `name`, `hostname`,
/// `version` and `home`, each a string that is not empty; `None` (400) for anything else.
pub(super) fn machine(header: Option<&str>) -> Option<Value> {
    let header = header?;
    if header.len() > 8192 {
        return None;
    }
    let facts: Value = serde_json::from_slice(&base64url(header)?).ok()?;
    let filled = |name: &str| {
        facts[name]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty())
    };
    ["name", "hostname", "version", "home"]
        .into_iter()
        .all(filled)
        .then_some(facts)
}

/// Base64url with no padding, decoded; `None` for any other character.
fn base64url(text: &str) -> Option<Vec<u8>> {
    let mut bits: u32 = 0;
    let mut held = 0_u32;
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for character in text.bytes() {
        let value = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push(u8::try_from((bits >> held) & 0xff).ok()?);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_reads_what_the_daemon_writes() {
        assert_eq!(base64url("eyJhIjoxfQ").unwrap(), br#"{"a":1}"#);
        assert!(base64url("ey+J").is_none());
        let facts = "eyJuYW1lIjoiTSIsImhvc3RuYW1lIjoiaCIsInZlcnNpb24iOiIxIiwiaG9tZSI6Ii9ob21lIn0";
        assert!(machine(Some(facts)).is_some());
        assert!(machine(Some("eyJhIjoxfQ")).is_none());
        assert!(machine(None).is_none());
    }
}
