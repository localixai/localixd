//! A daemon under test: started as `localixd acp --embedded` in a fresh [`Home`], spoken to as a
//! client speaks to it (one JSON message per line on stdio), every message kept in its [`Trace`]
//! and checked against the schema of the version the connection speaks ([`Version`], chosen by
//! the case's `initialize`): every message the daemon sends, and on a v1 connection what the case
//! sends too.

use crate::{Direction, Failure, Home, Trace};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

/// How long a case waits for one answer before it fails: far longer than any answer takes, so a
/// failure is a missing answer, never a slow machine.
const ANSWER_WITHIN: Duration = Duration::from_secs(20);

/// The ACP version a connection speaks, chosen by its `initialize` as the SDK's protocol router
/// chooses (rust-sdk `md/protocol-v2.md`, "Version routing"): a request of version 2 or later is
/// v2's; one of 1, an older one or a malformed one is v1's. Before `initialize`, v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Version {
    /// Stable ACP v1 (`v1.schema.json`).
    V1,
    /// ACP v2, the daemon's own (`schema.unstable.json`).
    #[default]
    V2,
}

impl Version {
    /// The version an `initialize` request's params ask for, as the router reads them.
    #[must_use]
    pub fn asked(params: &Value) -> Self {
        match params["protocolVersion"].as_u64() {
            Some(asked) if asked >= 2 => Self::V2,
            Some(_) | None => Self::V1,
        }
    }

    /// What does not match this version's schema in a message that went `direction`;
    /// `answering` is the method of the request a response answers.
    #[must_use]
    pub fn mismatches(
        self,
        direction: Direction,
        message: &Value,
        answering: Option<&str>,
    ) -> Vec<String> {
        match self {
            Self::V1 => crate::schema::acp_v1().mismatches_of(direction, message, answering),
            Self::V2 => crate::schema::acp_v2().mismatches_of(direction, message, answering),
        }
    }
}

/// A running daemon and its client's side of the conversation.
#[derive(Debug)]
pub struct Daemon {
    binary: PathBuf,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    trace: Trace,
    next_id: u64,
    home: Home,
    version: Version,
}

impl Daemon {
    /// Starts the daemon at `binary` (the test's `CARGO_BIN_EXE_localixd`).
    ///
    /// # Errors
    /// A [`Failure`] when the process cannot start.
    pub fn start(binary: &Path) -> Result<Self, Failure> {
        Self::start_with(binary, |_home| Ok(()))
    }

    /// Starts the daemon after `prepare` wrote what the case needs into its folder
    /// (an `access.toml`, say).
    ///
    /// # Errors
    /// What `prepare` failed with, or what [`Daemon::start`] fails with.
    pub fn start_with(
        binary: &Path,
        prepare: impl FnOnce(&Home) -> Result<(), Failure>,
    ) -> Result<Self, Failure> {
        let home = Home::new();
        prepare(&home)?;
        let (child, stdin, lines) = spawn(binary, &home)?;
        Ok(Self {
            binary: binary.to_path_buf(),
            child: Some(child),
            stdin,
            lines,
            trace: Trace::default(),
            next_id: 1,
            home,
            version: Version::default(),
        })
    }

    /// Ends the daemon as a client does (its stdin closed) and starts another on the same folder,
    /// as a client of `acp --embedded` starts one per command: a new connection, to `initialize`
    /// again, its messages kept in the same trace.
    ///
    /// # Errors
    /// A [`Failure`] when the daemon did not end in time or the next one cannot start.
    pub fn restart(&mut self) -> Result<(), Failure> {
        let stdin = self.stdin.take();
        if let Some(child) = self.child.take()
            && !crate::stdio::stop(child, stdin, ANSWER_WITHIN)
        {
            return Err(Failure("the daemon did not exit when stdin closed".into()));
        }
        let (child, stdin, lines) = spawn(&self.binary, &self.home)?;
        self.child = Some(child);
        self.stdin = stdin;
        self.lines = lines;
        self.version = Version::default();
        Ok(())
    }

    /// The daemon's folder and the one its sessions work in.
    #[must_use]
    pub const fn home(&self) -> &Home {
        &self.home
    }

    /// The conversation so far.
    #[must_use]
    pub const fn trace(&self) -> &Trace {
        &self.trace
    }

    /// The version the connection speaks.
    #[must_use]
    pub const fn version(&self) -> Version {
        self.version
    }

    /// Sends a request and waits for its answer, a result or an error, as the whole message.
    /// Notifications that come meanwhile stay in the trace.
    ///
    /// # Errors
    /// A [`Failure`] when nothing answers in time, the daemon ends, a line is not JSON, or a
    /// message does not match the ACP v2 schema.
    pub fn request(&mut self, method: &str, params: &Value) -> Result<Value, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        if method == "initialize" {
            self.version = Version::asked(params);
        }
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send(message, None)?;
        loop {
            let message = self.receive(Some((id, method)))?;
            if message.get("id") == Some(&json!(id)) {
                return Ok(message);
            }
        }
    }

    /// Sends a request without waiting for its answer, for a case that answers the daemon's own
    /// requests meanwhile (a sign-in that asks a link and a form); [`Daemon::answered`] waits.
    ///
    /// # Errors
    /// A [`Failure`] when stdin is closed.
    pub fn call(&mut self, method: &str, params: &Value) -> Result<u64, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send(message, None)?;
        Ok(id)
    }

    /// Waits for the answer to the request `id` of `method` sent by [`Daemon::call`].
    ///
    /// # Errors
    /// A [`Failure`] as for [`Daemon::request`].
    pub fn answered(&mut self, id: u64, method: &str) -> Result<Value, Failure> {
        loop {
            let message = self.receive(Some((id, method)))?;
            if message.get("id") == Some(&json!(id)) {
                return Ok(message);
            }
        }
    }

    /// Answers the daemon's request `id` (a question it put: a permission) with `result`.
    ///
    /// # Errors
    /// A [`Failure`] when stdin is closed, or, on a v1 connection, the answer is not v1's.
    pub fn answer(&mut self, id: &Value, answering: &str, result: &Value) -> Result<(), Failure> {
        let message = json!({ "jsonrpc": "2.0", "id": id, "result": result });
        self.send(message, Some(answering))
    }

    /// Writes `message` and keeps it in the trace; on a v1 connection it is checked against v1's
    /// schema first (`answering`: the method of the daemon's request it answers).
    fn send(&mut self, message: Value, answering: Option<&str>) -> Result<(), Failure> {
        if self.version == Version::V1 {
            let found = self
                .version
                .mismatches(Direction::ToDaemon, &message, answering);
            if !found.is_empty() {
                return Err(Failure(format!(
                    "not ACP v1: {message}\n  {}",
                    found.join("\n  ")
                )));
            }
        }
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| Failure("stdin closed".into()))?;
        writeln!(stdin, "{message}").map_err(|error| self.ended(&error.to_string()))?;
        self.trace.push(Direction::ToDaemon, message);
        Ok(())
    }

    /// Waits for the daemon's next request of `method` (a question it puts to its clients) and
    /// gives the whole message, to answer by its id. What comes meanwhile stays in the trace.
    ///
    /// # Errors
    /// A [`Failure`] as for [`Daemon::request`].
    pub fn asked(&mut self, method: &str) -> Result<Value, Failure> {
        loop {
            let message = self.receive(None)?;
            if message.get("method") == Some(&json!(method)) && message.get("id").is_some() {
                return Ok(message);
            }
        }
    }

    /// Waits for the daemon's next notification of `method` (one it sends on its own, after an
    /// answer: a harness's first read ending) and gives its params. What comes meanwhile stays in
    /// the trace.
    ///
    /// # Errors
    /// A [`Failure`] as for [`Daemon::request`].
    pub fn notified(&mut self, method: &str) -> Result<Value, Failure> {
        loop {
            let message = self.receive(None)?;
            if message.get("method") == Some(&json!(method)) {
                return Ok(message["params"].clone());
            }
        }
    }

    /// Waits until `within` for the daemon's next notification of `method`, as
    /// [`Daemon::notified`] does, and gives `None` when none came by then: for a case that must
    /// do something again until the daemon hears it (a change made before a watch is armed).
    ///
    /// # Errors
    /// A [`Failure`] as for [`Daemon::request`], but for the deadline.
    pub fn notified_within(
        &mut self,
        method: &str,
        within: Duration,
    ) -> Result<Option<Value>, Failure> {
        loop {
            let Some(message) = self.receive_within(None, within)? else {
                return Ok(None);
            };
            if message.get("method") == Some(&json!(method)) {
                return Ok(Some(message["params"].clone()));
            }
        }
    }

    /// The daemon's next message, checked against the schema of the connection's version (as the
    /// answer to `answering` when it is one) and kept in the trace.
    fn receive(&mut self, answering: Option<(u64, &str)>) -> Result<Value, Failure> {
        self.receive_within(answering, ANSWER_WITHIN)?
            .ok_or_else(|| self.ended("no answer in time"))
    }

    /// [`Daemon::receive`] with its own deadline: `None` when nothing came by then.
    fn receive_within(
        &mut self,
        answering: Option<(u64, &str)>,
        within: Duration,
    ) -> Result<Option<Value>, Failure> {
        let line = match self.lines.recv_timeout(within) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => return Err(self.ended("stdout closed")),
        };
        let message: Value = serde_json::from_str(&line)
            .map_err(|error| Failure(format!("not JSON from the daemon ({error}): {line}")))?;
        let answering = answering
            .and_then(|(id, method)| (message.get("id") == Some(&json!(id))).then_some(method));
        let mismatches = self
            .version
            .mismatches(Direction::FromDaemon, &message, answering);
        if !mismatches.is_empty() {
            return Err(Failure(format!(
                "not ACP {:?}: {line}\n  {}",
                self.version,
                mismatches.join("\n  ")
            )));
        }
        self.trace.push(Direction::FromDaemon, message.clone());
        Ok(Some(message))
    }

    /// A failure that says what the daemon said on stderr, for a run that went wrong.
    fn ended(&self, why: &str) -> Failure {
        let log = std::fs::read_to_string(self.home.path().join("stderr.log")).unwrap_or_default();
        let tail: Vec<&str> = log.lines().rev().take(5).collect();
        Failure(format!("the daemon: {why}; stderr: {tail:?}"))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Closing stdin is how a client ends `acp`: the daemon stops its harnesses and exits.
        // One that has not exited within `ANSWER_WITHIN` is killed, and the run says so.
        let stdin = self.stdin.take();
        let Some(child) = self.child.take() else {
            return;
        };
        let pid = child.id();
        if !crate::stdio::stop(child, stdin, ANSWER_WITHIN) {
            eprintln!("conformance: daemon {pid} did not exit when stdin closed; killed");
        }
    }
}

/// `binary` started as `acp --embedded` on `home`, its log in `stderr.log` there (appended, so a
/// restarted daemon's lines follow the first's): the child, its stdin and its stdout's lines.
fn spawn(
    binary: &Path,
    home: &Home,
) -> Result<(Child, Option<ChildStdin>, Receiver<String>), Failure> {
    let stderr = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.path().join("stderr.log"))
        .map_err(|error| Failure(format!("stderr log: {error}")))?;
    let mut child = Command::new(binary)
        .args(["acp", "--embedded"])
        .env("LOCALIXD_HOME", home.path())
        .env("LOCALIXD_LOG", "warn")
        .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
        .env("PATH", path_with(home.bin()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr)
        .spawn()
        .map_err(|error| Failure(format!("the daemon did not start: {error}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Failure("no stdout".into()))?;
    let lines = crate::stdio::lines_of(stdout)?;
    let stdin = child.stdin.take();
    Ok((child, stdin, lines))
}

/// This process's PATH with `bin` first.
fn path_with(bin: &Path) -> std::ffi::OsString {
    let mut path = bin.as_os_str().to_owned();
    if let Some(rest) = std::env::var_os("PATH") {
        path.push(":");
        path.push(rest);
    }
    path
}
