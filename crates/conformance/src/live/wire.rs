//! The live check's side of the wire: every request it sends is a typed value of the ACP SDK (of
//! the version the run speaks, v2 or stable v1) or of our contract ([`Rpc`]), every answer to
//! the daemon's questions a typed response, and every message, both ways, is checked against
//! that version's schema of its method's type before it is sent or after it comes; a mismatch is
//! a finding, never a stop. Nothing here writes JSON by
//! hand: a message's shape is the type's.

use super::finding::{FindingKind, Findings};
use crate::{Direction, Version};
use localixd_contracts::acp::{
    self, AGENT_METHOD_NAMES, CloseSessionRequest, CloseSessionResponse, InitializeRequest,
    InitializeResponse, JsonRpcMessage, ListSessionsRequest, ListSessionsResponse,
    NewSessionRequest, NewSessionResponse, PromptRequest, PromptResponse, Request, RequestId,
    Response, ResumeSessionRequest, ResumeSessionResponse, SetSessionConfigOptionRequest,
    SetSessionConfigOptionResponse,
};
use localixd_contracts::ext::methods::Call;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write;
use std::marker::PhantomData;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Instant;

/// A method the live check calls: its name, what it sends and what it answers, all types.
pub(crate) trait Rpc {
    /// The method's name on the wire, from the SDK's or our contract's own table.
    const METHOD: &'static str;
    /// What it sends.
    type Params: Serialize;
    /// What it answers.
    type Answer: DeserializeOwned;
}

/// Each ACP request type the scenario sends, with its name from the SDK's table.
macro_rules! acp_calls {
    ($($request:ty => $answer:ty = $name:ident;)*) => {
        $(
            impl Rpc for $request {
                const METHOD: &'static str = AGENT_METHOD_NAMES.$name;
                type Params = Self;
                type Answer = $answer;
            }
        )*
    };
}

acp_calls! {
    InitializeRequest => InitializeResponse = initialize;
    NewSessionRequest => NewSessionResponse = session_new;
    SetSessionConfigOptionRequest => SetSessionConfigOptionResponse = session_set_config_option;
    PromptRequest => PromptResponse = session_prompt;
    ListSessionsRequest => ListSessionsResponse = session_list;
    CloseSessionRequest => CloseSessionResponse = session_close;
    ResumeSessionRequest => ResumeSessionResponse = session_resume;
}

/// A method of ours (`_ai.localix/*`), as our contract names and types it.
pub(crate) struct Ours<C>(PhantomData<C>);

impl<C: Call> Rpc for Ours<C> {
    const METHOD: &'static str = C::NAME;
    type Params = C::Params;
    type Answer = C::Result;
}

/// Why the wire stopped carrying messages.
#[derive(Debug, thiserror::Error)]
pub(crate) enum WireError {
    /// Nothing came by the step's deadline.
    #[error("nothing came by the deadline")]
    Deadline,
    /// The daemon closed its stdout, or its stdin is closed.
    #[error("the daemon ended")]
    Ended,
    /// A message could not be written to the daemon.
    #[error("writing to the daemon: {0}")]
    Write(#[from] std::io::Error),
    /// A typed value did not become JSON.
    #[error("encoding a message: {0}")]
    Encode(#[from] serde_json::Error),
}

/// A message from the daemon, checked, by what it is.
#[derive(Debug)]
pub(crate) enum Incoming {
    /// The answer to one of our requests.
    Answer {
        /// Our request's id.
        id: i64,
        /// The method it answers.
        method: &'static str,
        /// The whole message.
        message: Value,
    },
    /// A question the daemon asks us.
    Request {
        /// Its id, to answer by.
        id: RequestId,
        /// Its method.
        method: String,
        /// The whole message.
        message: Value,
    },
    /// A notification.
    Notification {
        /// Its method.
        method: String,
        /// The whole message.
        message: Value,
    },
}

/// One connection to a daemon: where messages go (`W`, its stdin) and the lines that come.
pub(crate) struct Wire<W> {
    out: Option<W>,
    lines: Receiver<String>,
    next_id: i64,
    pending: BTreeMap<i64, &'static str>,
    pub(crate) findings: Findings,
    /// The ACP version the connection speaks, whose schema every message is held to.
    version: Version,
}

impl<W: Write> Wire<W> {
    /// A wire speaking `version`, writing to `out` and reading `lines`, its findings for
    /// `harness`.
    pub(crate) fn new(out: W, lines: Receiver<String>, harness: &str, version: Version) -> Self {
        Self {
            out: Some(out),
            lines,
            next_id: 1,
            pending: BTreeMap::new(),
            findings: Findings::new(harness),
            version,
        }
    }

    /// The ACP version the connection speaks.
    pub(crate) const fn version(&self) -> Version {
        self.version
    }

    /// Sends the request `params` of `R` and gives its id.
    pub(crate) fn request<R: Rpc>(&mut self, params: &R::Params) -> Result<i64, WireError> {
        let id = self.next_id;
        self.next_id += 1;
        let request = Request {
            id: RequestId::Number(id),
            method: R::METHOD.into(),
            params: Some(params),
        };
        let message = serde_json::to_value(JsonRpcMessage::wrap(request))?;
        self.pending.insert(id, R::METHOD);
        self.send(&message, None).map(|()| id)
    }

    /// Answers the daemon's question `id` of `method`.
    pub(crate) fn answer<T: Serialize>(
        &mut self,
        id: RequestId,
        method: &str,
        result: Result<T, acp::Error>,
    ) -> Result<(), WireError> {
        let message = serde_json::to_value(JsonRpcMessage::wrap(Response::new(id, result)))?;
        self.send(&message, Some(method))
    }

    /// Checks `message` as the client's and writes it on its line.
    fn send(&mut self, message: &Value, answering: Option<&str>) -> Result<(), WireError> {
        let mismatches = self
            .version
            .mismatches(Direction::ToDaemon, message, answering);
        for mismatch in mismatches {
            self.findings
                .add(FindingKind::Schema, mismatch, Some(message));
        }
        let out = self.out.as_mut().ok_or(WireError::Ended)?;
        writeln!(out, "{message}")?;
        out.flush()?;
        Ok(())
    }

    /// The daemon's next message, checked, by `deadline`. A line that is not a message is a
    /// finding, and the wait goes on.
    pub(crate) fn next(&mut self, deadline: Instant) -> Result<Incoming, WireError> {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = match self.lines.recv_timeout(left) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return Err(WireError::Deadline),
                Err(RecvTimeoutError::Disconnected) => return Err(WireError::Ended),
            };
            let message = match serde_json::from_str::<Value>(&line) {
                Ok(message) => message,
                Err(error) => {
                    let detail = format!("not JSON ({error}): {line}");
                    self.findings.add(FindingKind::Parse, detail, None);
                    continue;
                }
            };
            if let Some(incoming) = self.classify(message) {
                return Ok(incoming);
            }
        }
    }

    /// What `message` is, after its check; `None` for one that answers nothing of ours or has
    /// an id that is no JSON-RPC id (a finding each).
    fn classify(&mut self, message: Value) -> Option<Incoming> {
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let id = message.get("id").cloned();
        let incoming = match (method, id) {
            (Some(method), Some(id)) => match serde_json::from_value::<RequestId>(id) {
                Ok(id) => Some(Incoming::Request {
                    id,
                    method,
                    message,
                }),
                Err(error) => {
                    self.findings.add(
                        FindingKind::Parse,
                        format!("request id: {error}"),
                        Some(&message),
                    );
                    None
                }
            },
            (Some(method), None) => Some(Incoming::Notification { method, message }),
            (None, id) => {
                let ours = id.as_ref().and_then(Value::as_i64);
                let pending =
                    ours.and_then(|id| self.pending.remove(&id).map(|method| (id, method)));
                if let Some((id, method)) = pending {
                    Some(Incoming::Answer {
                        id,
                        method,
                        message,
                    })
                } else {
                    let detail = "an answer to no request of ours".to_owned();
                    self.findings
                        .add(FindingKind::Scenario, detail, Some(&message));
                    None
                }
            }
        };
        let (message, answering) = match &incoming {
            Some(Incoming::Answer {
                method, message, ..
            }) => (message, Some(*method)),
            Some(Incoming::Request { message, .. } | Incoming::Notification { message, .. }) => {
                (message, None)
            }
            None => return None,
        };
        let mismatches = self
            .version
            .mismatches(Direction::FromDaemon, message, answering);
        for mismatch in mismatches {
            self.findings
                .add(FindingKind::Schema, mismatch, Some(message));
        }
        incoming
    }

    /// The daemon's stdin, taken: the wire sends nothing more.
    pub(crate) fn close(&mut self) -> Option<W> {
        self.out.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use localixd_contracts::acp::SessionConfigOptionValue;
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::mpsc::sync_channel;
    use std::time::Duration;

    /// A message no typed value makes, a v1-shaped `session/set_config_option` (its value bare,
    /// no `type`), injected raw where every message goes, is a finding carrying the whole
    /// message; the typed one is not; and a finding never stops a message.
    #[test]
    fn a_wrong_message_injected_raw_is_a_finding() {
        let (_send, lines) = sync_channel(1);
        let mut wire = Wire::new(Vec::new(), lines, "fake", Version::V2);
        let value = SessionConfigOptionValue::id("fast");
        let typed = SetSessionConfigOptionRequest::new("s", "model", value);
        wire.request::<SetSessionConfigOptionRequest>(&typed)
            .unwrap();
        assert_eq!(wire.findings.all(), []);
        let raw = json!({ "jsonrpc": "2.0", "id": 9, "method": "session/set_config_option",
            "params": { "sessionId": "s", "configId": "model", "value": "fast" } });
        wire.send(&raw, None).unwrap();
        let found = wire.findings.all();
        assert_ne!(found, []);
        for finding in found {
            assert_eq!(finding.kind, FindingKind::Schema);
            assert_eq!(finding.message.as_ref(), Some(&raw));
        }
        let written = String::from_utf8(wire.close().unwrap()).unwrap();
        assert_eq!(written.lines().count(), 2);
    }

    /// An answer of another shape, a flat list of model names where v2 has typed options, is a
    /// finding, and is still handed on as the answer it is.
    #[test]
    fn a_wrong_answer_is_a_finding() {
        let (send, lines) = sync_channel(1);
        let mut wire = Wire::new(Vec::new(), lines, "fake", Version::V2);
        let new = NewSessionRequest::new(PathBuf::from("/tmp"));
        let id = wire.request::<NewSessionRequest>(&new).unwrap();
        let flat = json!({ "jsonrpc": "2.0", "id": id, "result": { "sessionId": "s",
            "configOptions": [{ "configId": "model", "name": "Model", "currentValue": "fast",
                "options": ["fast", "smart"] }] } });
        send.send(flat.to_string()).unwrap();
        let incoming = wire.next(Instant::now() + Duration::from_secs(5)).unwrap();
        assert!(matches!(incoming, Incoming::Answer { id: got, .. } if got == id));
        let found = wire.findings.all();
        assert!(
            found
                .iter()
                .any(|finding| finding.kind == FindingKind::Schema)
        );
        assert!(
            found
                .iter()
                .all(|finding| finding.message.as_ref() == Some(&flat))
        );
    }
}
