//! A harness's own program asked for its usage (its definition's `limits` with `ask`, S8): what
//! the shell runs ([`Ask`]: a literal argv and the base environment, S3), the conversation it
//! holds over the program's stdio, one JSON-RPC message a line ([`Conversation`], sans-IO: the
//! shell writes the lines it gives and hands it each line read), and why an ask gave no answer
//! ([`AskFailure`]). Only the last answer's `result` comes back to the core; nothing else the
//! program says is kept or passed on.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// The most lines a program may say before the answer the conversation waits for (S6): its
/// notifications and anything else it writes on its output.
pub const ASK_LINES: usize = 256;

/// One message to the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskCall {
    /// Its method.
    pub method: String,
    /// Its params.
    pub params: Option<Map<String, Value>>,
    /// Whether it is a notification (no answer waited for).
    pub notification: bool,
}

/// A program to ask: how to run it and what to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// Its literal argv, the command first (an absolute path or a bare name on PATH).
    pub argv: Vec<String>,
    /// Its whole environment: the base set (S3).
    pub env: BTreeMap<String, String>,
    /// The messages, in order; the answer to the last request is the one kept.
    pub calls: Vec<AskCall>,
}

/// Why an ask gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskFailure {
    /// The program did not start.
    NotStarted(String),
    /// Its output ended before the answer.
    Ended,
    /// It did not answer before the deadline.
    Late,
    /// It said more lines than an answer takes, or a line past the bound (S6).
    TooMuch,
    /// It answered a request with an error.
    Refused {
        /// The request's method.
        method: String,
        /// The error's code.
        code: i64,
    },
    /// There was no request to answer.
    NothingAsked,
}

impl std::fmt::Display for AskFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotStarted(why) => write!(formatter, "the program did not start: {why}"),
            Self::Ended => formatter.write_str("the program ended before it answered"),
            Self::Late => formatter.write_str("the program did not answer in time"),
            Self::TooMuch => formatter.write_str("the program said more than an answer takes"),
            Self::Refused { method, code } => {
                write!(formatter, "the program refused {method} with code {code}")
            }
            Self::NothingAsked => formatter.write_str("nothing was asked"),
        }
    }
}

/// What follows a line heard.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Write these lines, then go on reading.
    Write(Vec<String>),
    /// Go on reading.
    Wait,
    /// The last request's answer: its `result`.
    Answered(Value),
    /// The ask is over without an answer.
    Failed(AskFailure),
}

/// The conversation with one program: each message written in order, a request's answer waited
/// for before the next is written; requests numbered from 1 by their place.
#[derive(Debug, Clone)]
pub struct Conversation {
    calls: Vec<AskCall>,
    next: usize,
    waiting: Option<usize>,
    heard: usize,
}

impl Conversation {
    /// A conversation of `calls`, and what starts it: the lines to write first, up to and with
    /// the first request (a failure when there is none).
    #[must_use]
    pub fn begin(calls: Vec<AskCall>) -> (Self, Heard) {
        let mut conversation = Self {
            calls,
            next: 0,
            waiting: None,
            heard: 0,
        };
        let first = conversation.go_on();
        (conversation, first)
    }

    /// A line the program wrote. Anything but the answer waited for (a notification, a request
    /// of its own, a line that is not JSON) is passed over, up to [`ASK_LINES`].
    pub fn heard(&mut self, line: &str) -> Heard {
        self.heard = self.heard.saturating_add(1);
        let Some(waiting) = self.waiting else {
            return Heard::Failed(AskFailure::NothingAsked);
        };
        let answer = serde_json::from_str::<Value>(line)
            .ok()
            .filter(|message| is_answer_to(message, waiting));
        let Some(answer) = answer else {
            return if self.heard >= ASK_LINES {
                Heard::Failed(AskFailure::TooMuch)
            } else {
                Heard::Wait
            };
        };
        if let Some(error) = answer.get("error") {
            let method = self
                .calls
                .get(waiting)
                .map_or_else(String::new, |call| call.method.clone());
            let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
            return Heard::Failed(AskFailure::Refused { method, code });
        }
        self.waiting = None;
        if self
            .calls
            .iter()
            .skip(self.next)
            .all(|call| call.notification)
        {
            return Heard::Answered(answer.get("result").cloned().unwrap_or(Value::Null));
        }
        self.go_on()
    }

    /// The lines from the next message up to and with the next request, which is then waited
    /// for; none left to ask is a failure.
    fn go_on(&mut self) -> Heard {
        let mut lines = Vec::new();
        while let Some(call) = self.calls.get(self.next) {
            let at = self.next;
            self.next += 1;
            lines.push(line(call, (!call.notification).then_some(at + 1)));
            if !call.notification {
                self.waiting = Some(at);
                return Heard::Write(lines);
            }
        }
        Heard::Failed(AskFailure::NothingAsked)
    }
}

/// Whether `message` answers the request at place `at` (its id `at + 1`): a result or an error.
fn is_answer_to(message: &Value, at: usize) -> bool {
    let id = message.get("id").and_then(Value::as_u64);
    let answers = message.get("result").is_some() || message.get("error").is_some();
    answers && id.and_then(|id| usize::try_from(id).ok()) == Some(at + 1)
}

/// One message as a line: a request with its id, or a notification without one.
fn line(call: &AskCall, id: Option<usize>) -> String {
    let mut message = json!({ "jsonrpc": "2.0", "method": call.method });
    if let Some(id) = id {
        message["id"] = json!(id);
    }
    if let Some(params) = &call.params {
        message["params"] = Value::Object(params.clone());
    }
    message.to_string()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    use super::*;

    fn call(method: &str, notification: bool) -> AskCall {
        AskCall {
            method: method.to_owned(),
            params: None,
            notification,
        }
    }

    fn calls() -> Vec<AskCall> {
        vec![
            call("initialize", false),
            call("initialized", true),
            call("read", false),
        ]
    }

    #[test]
    fn each_request_is_written_after_the_answer_before_it_and_the_last_answer_is_kept() {
        let (mut talk, first) = Conversation::begin(calls());
        let Heard::Write(first) = first else {
            panic!("the first request");
        };
        let first: Vec<Value> = first
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            first,
            [json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" })]
        );
        assert_eq!(talk.heard(r#"{"method":"noise","params":{}}"#), Heard::Wait);
        assert_eq!(talk.heard("not json"), Heard::Wait);
        assert_eq!(talk.heard(r#"{"id":2,"result":{}}"#), Heard::Wait);
        let Heard::Write(next) = talk.heard(r#"{"id":1,"result":{"ok":true}}"#) else {
            panic!("the next messages");
        };
        assert_eq!(next.len(), 2);
        assert!(next[0].contains("initialized") && !next[0].contains("\"id\""));
        assert!(next[1].contains(r#""id":3"#));
        let answer = talk.heard(r#"{"id":3,"result":{"limits":1}}"#);
        assert_eq!(answer, Heard::Answered(json!({ "limits": 1 })));
    }

    #[test]
    fn an_error_answer_or_too_many_lines_end_the_ask() {
        let (mut talk, _first) = Conversation::begin(calls());
        let refused = talk.heard(r#"{"id":1,"error":{"code":-32600,"message":"no"}}"#);
        let expected = AskFailure::Refused {
            method: "initialize".to_owned(),
            code: -32600,
        };
        assert_eq!(refused, Heard::Failed(expected));
        let (mut talk, _first) = Conversation::begin(calls());
        let said: Vec<Heard> = (0..ASK_LINES).map(|_| talk.heard("{}")).collect();
        assert_eq!(said.last(), Some(&Heard::Failed(AskFailure::TooMuch)));
        let (_talk, nothing) = Conversation::begin(vec![call("initialized", true)]);
        assert_eq!(nothing, Heard::Failed(AskFailure::NothingAsked));
    }
}
