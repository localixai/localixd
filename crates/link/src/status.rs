//! `link.status.json`: how the running daemon's link fares,
//! so `localixd link --status` can say it without a connection of its own. Names the service,
//! never the credential. Pure: the shell passes each moment in and writes [`LinkStatus::text`]
//! whole; trusted only while a daemon answers on the home's socket.

use localixd_contracts::time::Timestamp;
use serde_json::Value;

use crate::io::Report;

/// The link's state as the file says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// No link: none set, or its credential missing; also a link not reported on yet.
    Off,
    /// Up.
    Up,
    /// Down, dialling again.
    Down,
}

impl State {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Up => "up",
            Self::Down => "down",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::Off, Self::Up, Self::Down]
            .into_iter()
            .find(|state| state.as_str() == text)
    }
}

/// The last reason the link went down, kept while it is up again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastError {
    /// Why.
    pub reason: String,
    /// When.
    pub at: Timestamp,
}

/// The status file's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkStatus {
    /// The daemon's process id.
    pub pid: u32,
    /// The link's state.
    pub state: State,
    /// The link in use, if any.
    pub url: Option<String>,
    /// When `state` last changed.
    pub since: Timestamp,
    /// The last drop's reason.
    pub last_error: Option<LastError>,
}

/// A string as `JSON.stringify` writes it.
fn quoted(text: &str) -> String {
    Value::from(text).to_string()
}

impl LinkStatus {
    /// A daemon with no link yet: `off` since `at`.
    #[must_use]
    pub fn new(pid: u32, at: Timestamp) -> Self {
        Self {
            pid,
            state: State::Off,
            url: None,
            since: at,
            last_error: None,
        }
    }

    /// The link in use now (or none), `off` until it reports; the last error is kept only with
    /// a link.
    pub fn linked(&mut self, url: Option<&str>, at: Timestamp) {
        self.state = State::Off;
        self.since = at;
        self.url = url.map(str::to_owned);
        if url.is_none() {
            self.last_error = None;
        }
    }

    /// What the link reported; a stream refused does not change the link's own state.
    pub fn report(&mut self, report: &Report, at: Timestamp) {
        let state = match report {
            Report::Up => State::Up,
            Report::Down { reason, .. } => {
                self.last_error = Some(LastError {
                    reason: reason.clone(),
                    at: at.clone(),
                });
                State::Down
            }
            Report::Refused { .. } => return,
        };
        if self.state != state {
            self.state = state;
            self.since = at;
        }
    }

    /// The file's text: `JSON.stringify(status) + "\n"`, keys in this order (`pid`, `state`,
    /// `since`, `url`, `lastError`), those absent left out: the file's format.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = format!(
            "{{\"pid\":{},\"state\":\"{}\",\"since\":{}",
            self.pid,
            self.state.as_str(),
            quoted(self.since.as_str())
        );
        if let Some(url) = &self.url {
            text.push_str(",\"url\":");
            text.push_str(&quoted(url));
        }
        if let Some(last) = &self.last_error {
            text.push_str(",\"lastError\":{\"reason\":");
            text.push_str(&quoted(&last.reason));
            text.push_str(",\"at\":");
            text.push_str(&quoted(last.at.as_str()));
            text.push('}');
        }
        text.push_str("}\n");
        text
    }

    /// The file read back: `None` for anything that is not an object with a known `state` and a
    /// `since`. Strict where only a hand-edited file would differ:
    /// `pid` must be a process id and the moments ISO 8601, as the daemon writes them; a `url`
    /// or `lastError` of another shape is left out.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        let state = State::parse(value.get("state")?.as_str()?)?;
        let since = moment(value.get("since")?)?;
        let pid = u32::try_from(value.get("pid")?.as_u64()?).ok()?;
        let url = value.get("url").and_then(Value::as_str).map(str::to_owned);
        let last_error = value.get("lastError").and_then(|last| {
            Some(LastError {
                reason: last.get("reason")?.as_str()?.to_owned(),
                at: moment(last.get("at")?)?,
            })
        });
        Some(Self {
            pid,
            state,
            url,
            since,
            last_error,
        })
    }
}

fn moment(value: &Value) -> Option<Timestamp> {
    Timestamp::try_from(value.as_str()?.to_owned()).ok()
}

#[cfg(test)]
mod tests;
