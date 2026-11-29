//! `access.log`: one JSON line per connection let in or turned away, browser paired or device
//! revoked, appended by a running `serve` alone; ids, names and reasons only, never what a call
//! carried (S7). It is bounded as the daemon's log is (`localixd_fs::append`, 5 MB, one file moved
//! aside), and read by `devices log` and for each device's `lastSeen`: its last `connect`, as far
//! as the two files still go back. Written on a real connection only; nothing reads or writes it on
//! a timer.

use std::collections::BTreeMap;
use std::path::Path;

use localixd_contracts::time::Timestamp;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

/// The file's name in the daemon's folder.
pub const ACCESS_LOG: &str = "access.log";

/// Which way a connection came.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    /// The Unix socket.
    Socket,
    /// The TCP port.
    Tcp,
    /// A stream of the link.
    Link,
}

/// One event as it is written: `{at, event, ...}`, its fields in the file's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessEvent {
    /// A connection let in, as the device it is.
    Connect {
        /// The device.
        device: String,
        /// Which way.
        via: Via,
    },
    /// A connection turned away, and why (never what it sent).
    Refused {
        /// Which way.
        via: Via,
        /// The HTTP status a listener answered it with; none for a link stream's.
        status: Option<u16>,
        /// Why, as the close says it.
        reason: String,
    },
    /// A browser paired: its key made a device.
    Paired {
        /// The device it became.
        device: String,
        /// Which way.
        via: Via,
        /// Under whose invite.
        reason: String,
    },
    /// A connected device no longer let in, and what was closed.
    Revoked {
        /// The device.
        device: String,
        /// What was closed.
        reason: String,
    },
}

/// The fields of a line, in this order (`at`, `event`, `device`, `via`, `status`, `reason`): the
/// file's format.
#[derive(Serialize)]
struct Line<'a> {
    at: &'a str,
    event: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    device: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    via: Option<Via>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
}

impl AccessEvent {
    /// The event's line at `at`, its newline included.
    #[must_use]
    pub fn line(&self, at: &Timestamp) -> String {
        let at = at.as_str();
        let line = match self {
            Self::Connect { device, via } => Line {
                at,
                event: "connect",
                device: Some(device),
                via: Some(*via),
                status: None,
                reason: None,
            },
            Self::Refused {
                via,
                status,
                reason,
            } => Line {
                at,
                event: "refused",
                device: None,
                via: Some(*via),
                status: *status,
                reason: Some(reason),
            },
            Self::Paired {
                device,
                via,
                reason,
            } => Line {
                at,
                event: "paired",
                device: Some(device),
                via: Some(*via),
                status: None,
                reason: Some(reason),
            },
            Self::Revoked { device, reason } => Line {
                at,
                event: "revoked",
                device: Some(device),
                via: None,
                status: None,
                reason: Some(reason),
            },
        };
        // A line of strings and closed words always serializes.
        let mut text = serde_json::to_string(&line).unwrap_or_default();
        text.push('\n');
        text
    }
}

/// A line read back, its fields in the order the line has them (as `JSON.parse` keeps them).
#[derive(Debug, Clone, PartialEq)]
pub struct Entry(Vec<(String, serde_json::Value)>);

impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = Entry;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Entry, A::Error> {
                let mut fields = Vec::with_capacity(map.size_hint().unwrap_or(4));
                while let Some(field) = map.next_entry::<String, serde_json::Value>()? {
                    fields.retain(|(name, _): &(String, _)| *name != field.0);
                    fields.push(field);
                }
                Ok(Entry(fields))
            }
        }
        deserializer.deserialize_map(Fields)
    }
}

impl Entry {
    fn text(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(field, _)| field == name)
            .and_then(|(_, value)| value.as_str())
    }

    /// `devices log`'s line: `<at> <event padded to 8> <the other fields as JSON>`; none for a
    /// line without its moment or its event.
    #[must_use]
    pub fn shown(&self) -> Option<String> {
        let (at, event) = (self.text("at")?, self.text("event")?);
        let rest: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
        drop(rest);
        let mut json = String::from("{");
        let mut first = true;
        for (name, value) in self
            .0
            .iter()
            .filter(|(name, _)| name != "at" && name != "event")
        {
            if !first {
                json.push(',');
            }
            first = false;
            json.push_str(&serde_json::to_string(name).ok()?);
            json.push(':');
            json.push_str(&serde_json::to_string(value).ok()?);
        }
        json.push('}');
        Some(format!("{at} {event:<8} {json}"))
    }
}

/// The log's entries, oldest first (the file moved aside, then the file), those of `device`
/// alone when it is named; a line cut by a crash, or not an object, is no entry.
#[must_use]
pub fn read(home: &Path, device: Option<&str>) -> Vec<Entry> {
    let log = localixd_fs::append::Appender::new(home.join(ACCESS_LOG), 0);
    let text = [log.aside(), log.path()]
        .iter()
        .map(|path| std::fs::read_to_string(path).unwrap_or_default())
        .collect::<String>();
    text.split('\n')
        .filter(|line| !line.is_empty())
        .filter_map(|line| serde_json::from_str::<Entry>(line).ok())
        .filter(|entry| device.is_none_or(|device| entry.text("device") == Some(device)))
        .collect()
}

/// Each device's last connection, as far as the log still goes back.
#[must_use]
pub fn last_seen(home: &Path) -> BTreeMap<String, Timestamp> {
    let mut seen = BTreeMap::new();
    for entry in read(home, None) {
        if entry.text("event") != Some("connect") {
            continue;
        }
        let (Some(device), Some(at)) = (entry.text("device"), entry.text("at")) else {
            continue;
        };
        if let Ok(at) = Timestamp::try_from(at.to_owned()) {
            seen.insert(device.to_owned(), at);
        }
    }
    seen
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    use super::*;

    #[test]
    fn a_line_has_the_files_fields_in_its_order() {
        let at = Timestamp::from_unix_millis(0).unwrap();
        let refused = AccessEvent::Refused {
            via: Via::Link,
            status: None,
            reason: "unknown_key".to_owned(),
        };
        assert_eq!(
            refused.line(&at),
            "{\"at\":\"1970-01-01T00:00:00.000Z\",\"event\":\"refused\",\"via\":\"link\",\
             \"reason\":\"unknown_key\"}\n"
        );
    }

    #[test]
    fn a_line_read_back_keeps_its_fields_in_order() {
        let line = r#"{"at":"t","event":"refused","via":"tcp","status":401,"reason":"no"}"#;
        let entry: Entry = serde_json::from_str(line).unwrap();
        assert_eq!(
            entry.shown().unwrap(),
            r#"t refused  {"via":"tcp","status":401,"reason":"no"}"#
        );
    }
}
