//! A client of the fake agent run as its process (`fake-agent`), as the TypeScript test kit's
//! `TestClient` drives the in-process one: it answers permissions and forms by its settings,
//! keeps every update, question, withdrawal and completion, and checks every message the agent
//! sends against the official ACP v2 schema (the errors are asserted empty when it is dropped);
//! one started with [`Client::v1`] holds both ways to stable v1's schema instead.

use localixd_conformance::{Direction, acp_v1_mismatches};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

/// Far longer than any answer takes: a failure is a missing answer, never a slow machine.
pub(crate) const WITHIN: Duration = Duration::from_secs(20);

/// How the client answers a question: `None` never answers it.
pub(crate) type Answer = fn(&Value) -> Option<Value>;

/// The first option, as a person who allows everything would choose.
pub(crate) fn allow_first(params: &Value) -> Option<Value> {
    let option = params["options"][0]["optionId"].clone();
    Some(json!({ "outcome": { "outcome": "selected", "optionId": option } }))
}

/// Declines every form.
pub(crate) fn decline(_params: &Value) -> Option<Value> {
    Some(json!({ "action": "decline" }))
}

pub(crate) struct Client {
    pub(crate) child: Child,
    pub(crate) stdin: Option<ChildStdin>,
    pub(crate) lines: Receiver<String>,
    pub(crate) next: u64,
    /// The requests the client sent and the method of each, by id.
    pub(crate) methods: BTreeMap<u64, String>,
    /// Answers that came, by id.
    pub(crate) answers: BTreeMap<u64, Value>,
    /// Questions not answered yet, by the agent's id.
    pub(crate) open: Vec<Value>,
    pub(crate) permission: Answer,
    pub(crate) form: Answer,
    pub(crate) updates: Vec<Value>,
    pub(crate) permissions: Vec<Value>,
    pub(crate) forms: Vec<Value>,
    pub(crate) withdrawn: Vec<Value>,
    pub(crate) completed: Vec<Value>,
    pub(crate) errors: Vec<String>,
    /// Whether the agent is the v1 fake (`FAKE_AGENT_ACP=1`): every message, both ways, is then
    /// checked against v1's schema.
    pub(crate) v1: bool,
}

impl Client {
    /// Starts `fake-agent` with `env`.
    pub(crate) fn start(env: &[(&str, &str)]) -> Self {
        Self::start_with(&[], env)
    }

    /// Starts `fake-agent <args>` with `env`.
    pub(crate) fn start_with(args: &[&str], env: &[(&str, &str)]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fake-agent"));
        command
            .args(args)
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (send, lines) = sync_channel(4096);
        std::thread::Builder::new()
            .name("fake-agent-stdout".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if send.send(line).is_err() {
                        break;
                    }
                }
            })
            .unwrap();
        Self {
            stdin: child.stdin.take(),
            child,
            lines,
            next: 1,
            methods: BTreeMap::new(),
            answers: BTreeMap::new(),
            open: Vec::new(),
            permission: allow_first,
            form: decline,
            updates: Vec::new(),
            permissions: Vec::new(),
            forms: Vec::new(),
            withdrawn: Vec::new(),
            completed: Vec::new(),
            errors: Vec::new(),
            v1: false,
        }
    }

    /// Starts the v1 fake (`FAKE_AGENT_ACP=1`) with `env`.
    pub(crate) fn v1(env: &[(&str, &str)]) -> Self {
        let mut env = env.to_vec();
        env.push(("FAKE_AGENT_ACP", "1"));
        let mut client = Self::start(&env);
        client.v1 = true;
        client
    }

    /// The agent's pid.
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Writes `message`; to the v1 fake, checked against v1's schema first (`answering`: the
    /// method of the agent's request it answers).
    fn write_checked(&mut self, message: &Value, answering: Option<&str>) {
        if self.v1 {
            let found = acp_v1_mismatches(Direction::ToDaemon, message, answering);
            self.errors.extend(
                found
                    .into_iter()
                    .map(|one| format!("sent {message}: {one}")),
            );
        }
        self.write(message);
    }

    fn write(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
    }

    /// Sends a request; its answer is [`Client::answer`]'s.
    pub(crate) fn send(&mut self, method: &str, params: &Value) -> u64 {
        let id = self.next;
        self.next += 1;
        self.methods.insert(id, method.to_owned());
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.write_checked(&request, None);
        id
    }

    /// Sends a notification.
    pub(crate) fn notify(&mut self, method: &str, params: &Value) {
        let note = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        self.write_checked(&note, None);
    }

    /// The whole answer to request `id`, once it came.
    pub(crate) fn answer(&mut self, id: u64) -> Value {
        self.until(|client| client.answers.contains_key(&id));
        self.answers.remove(&id).unwrap()
    }

    /// Sends a request and waits for its answer.
    pub(crate) fn request(&mut self, method: &str, params: impl Into<Value>) -> Value {
        let id = self.send(method, &params.into());
        self.answer(id)
    }

    /// `result`, or a panic naming the error.
    pub(crate) fn result(&mut self, method: &str, params: Value) -> Value {
        let answer = self.request(method, params);
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    /// The error code of request `id`'s answer.
    pub(crate) fn error_code(&mut self, id: u64) -> i64 {
        let answer = self.answer(id);
        answer["error"]["code"]
            .as_i64()
            .unwrap_or_else(|| panic!("no error: {answer}"))
    }

    /// Reads what the agent sends until `holds`.
    pub(crate) fn until(&mut self, holds: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + WITHIN;
        while !holds(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => self.heard(&line),
                Err(RecvTimeoutError::Timeout) => panic!("nothing came in time"),
                Err(RecvTimeoutError::Disconnected) => panic!("the agent ended"),
            }
        }
    }

    /// Reads what the agent sends for `within`, for a check that something did not come.
    pub(crate) fn listen(&mut self, within: Duration) {
        let deadline = Instant::now() + within;
        while let Ok(line) = self
            .lines
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            self.heard(&line);
        }
    }

    fn heard(&mut self, line: &str) {
        let message: Value = serde_json::from_str(line).unwrap();
        let id = message["id"].as_u64();
        let answering = id
            .and_then(|id| self.methods.get(&id))
            .filter(|_| message.get("method").is_none());
        let answering = answering.map(String::as_str);
        let mismatches = if self.v1 {
            acp_v1_mismatches(Direction::FromDaemon, &message, answering)
        } else {
            localixd_conformance::acp_mismatches(&message, answering)
        };
        self.errors
            .extend(mismatches.into_iter().map(|one| format!("{line}: {one}")));
        let params = message["params"].clone();
        match (message["method"].as_str(), id) {
            (Some("session/request_permission"), Some(_)) => {
                self.permissions.push(params);
                self.ask(&message, self.permission);
            }
            (Some("elicitation/create"), Some(_)) => {
                self.forms.push(params);
                self.ask(&message, self.form);
            }
            (Some("session/update"), None) => self.updates.push(params),
            (Some("elicitation/complete"), None) => self.completed.push(params),
            (Some("$/cancel_request"), None) => {
                // A withdrawn question is answered cancelled, as a client does.
                let gone = params["requestId"].clone();
                self.withdrawn.push(params);
                self.open.retain(|one| one != &gone);
                let error = json!({ "code": -32800, "message": "Request cancelled" });
                self.write(&json!({ "jsonrpc": "2.0", "id": gone, "error": error }));
            }
            (None, Some(id)) => {
                self.answers.insert(id, message);
            }
            (method @ (Some(_) | None), _) => panic!("unexpected {method:?}: {line}"),
        }
    }

    fn ask(&mut self, message: &Value, answer: Answer) {
        match answer(&message["params"]) {
            Some(result) => {
                let answer = json!({ "jsonrpc": "2.0", "id": message["id"], "result": result });
                self.write_checked(&answer, message["method"].as_str());
            }
            None => self.open.push(message["id"].clone()),
        }
    }

    /// Initializes the agent; its answer's result.
    pub(crate) fn initialize(&mut self) -> Value {
        let params = json!({ "protocolVersion": 2, "capabilities": {}, "info": { "name": "test", "version": "0" } });
        self.result("initialize", params)
    }

    /// A session in `cwd`; its result.
    pub(crate) fn new_session(&mut self, cwd: &str) -> Value {
        self.result("session/new", json!({ "cwd": cwd, "mcpServers": [] }))
    }

    /// Sends a prompt of one text; its request's id.
    pub(crate) fn prompt(&mut self, session: &str, text: &str) -> u64 {
        let prompt = json!([{ "type": "text", "text": text }]);
        self.send(
            "session/prompt",
            &json!({ "sessionId": session, "prompt": prompt }),
        )
    }

    /// Closes the agent's input and waits for it to exit.
    pub(crate) fn exit(mut self) -> ExitStatus {
        drop(self.stdin.take());
        self.child.wait().unwrap()
    }

    /// Waits for the agent to exit on its own (a `crash`).
    pub(crate) fn exited(&mut self) -> ExitStatus {
        let deadline = Instant::now() + WITHIN;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "the agent did not exit");
            while let Ok(line) = self.lines.recv_timeout(Duration::from_millis(50)) {
                self.heard(&line);
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _killed = self.child.kill();
        let _reaped = self.child.wait();
        if !std::thread::panicking() {
            assert_eq!(self.errors, Vec::<String>::new(), "not the ACP it speaks");
        }
    }
}
