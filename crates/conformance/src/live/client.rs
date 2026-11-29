//! The live check's client: `localixd acp --embedded` started with the person's folder, spoken to
//! only through the typed [`Wire`], in the ACP version the run asks for. A call waits for its answer with one deadline, handing on what
//! comes meanwhile: notifications to [`Seen`], the daemon's questions answered (a permission by
//! its allow-once option, by kind; anything else refused as a method this client has not).

use super::finding::{FindingKind, Findings};
use super::seen::Seen;
use super::wire::{Incoming, Rpc, Wire, WireError};
use crate::{Failure, Version, acp_v1};
use localixd_contracts::acp::{
    CLIENT_METHOD_NAMES, Error, PermissionOptionKind, RequestId, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, Response, SelectedPermissionOutcome,
};
use serde_json::Value;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

/// How long the daemon has to exit once its stdin closes, before it is killed.
const EXIT_WITHIN: Duration = Duration::from_secs(20);

/// A running daemon and the live check's side of its one connection.
pub(crate) struct Client {
    wire: Wire<ChildStdin>,
    child: Option<Child>,
    pid: u32,
    /// What its notifications told.
    pub(crate) seen: Seen,
}

impl Client {
    /// Starts `daemon` as `acp --embedded` with `home` as its folder and `env` added, to be
    /// spoken to in `version`; its findings are for `harness`.
    ///
    /// # Errors
    /// A [`Failure`] when the process or its reader cannot start.
    pub(crate) fn start(
        daemon: &Path,
        home: &Path,
        env: &[(String, String)],
        harness: &str,
        version: Version,
    ) -> Result<Self, Failure> {
        let mut child = Command::new(daemon)
            .args(["acp", "--embedded"])
            .env("LOCALIXD_HOME", home)
            .envs(env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| Failure(format!("{} did not start: {error}", daemon.display())))?;
        let pid = child.id();
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Failure("no stdout".into()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Failure("no stdin".into()))?;
        let lines = crate::stdio::lines_of(stdout)?;
        Ok(Self {
            wire: Wire::new(stdin, lines, harness, version),
            child: Some(child),
            pid,
            seen: Seen::new(version),
        })
    }

    /// The ACP version the connection speaks.
    pub(crate) const fn version(&self) -> Version {
        self.wire.version()
    }

    /// The daemon's process id.
    pub(crate) const fn pid(&self) -> u32 {
        self.pid
    }

    /// The run's findings.
    pub(crate) const fn findings(&mut self) -> &mut Findings {
        &mut self.wire.findings
    }

    /// Calls `R` with `params` and waits up to `within` for its answer, parsed into its type:
    /// `None` when it is an error or does not parse (a finding each).
    pub(crate) fn call<R: Rpc>(
        &mut self,
        params: &R::Params,
        within: Duration,
    ) -> Result<Option<R::Answer>, WireError> {
        let id = self.wire.request::<R>(params)?;
        let deadline = Instant::now() + within;
        loop {
            match self.wire.next(deadline)? {
                Incoming::Answer {
                    id: got, message, ..
                } if got == id => {
                    return Ok(self.typed::<R>(&message));
                }
                other @ (Incoming::Answer { .. }
                | Incoming::Request { .. }
                | Incoming::Notification { .. }) => self.hand_on(other)?,
            }
        }
    }

    /// Waits until the turn under way ends, by `deadline`, answering what it asks.
    pub(crate) fn until_ended(&mut self, deadline: Instant) -> Result<(), WireError> {
        self.until(deadline, Seen::ended)
    }

    /// Waits until what the notifications told makes `done` true, by `deadline`, answering what
    /// the daemon asks meanwhile.
    pub(crate) fn until(
        &mut self,
        deadline: Instant,
        done: impl Fn(&Seen) -> bool,
    ) -> Result<(), WireError> {
        while !done(&self.seen) {
            let incoming = self.wire.next(deadline)?;
            self.hand_on(incoming)?;
        }
        Ok(())
    }

    /// What came while no answer of it was awaited: a late answer is a finding, a question is
    /// answered, a notification noted.
    fn hand_on(&mut self, incoming: Incoming) -> Result<(), WireError> {
        match incoming {
            Incoming::Answer {
                method, message, ..
            } => {
                let detail = format!("an answer to {method} that came after its wait");
                self.findings()
                    .add(FindingKind::Scenario, detail, Some(&message));
                Ok(())
            }
            Incoming::Request {
                id,
                method,
                message,
            } => self.asked(id, &method, &message),
            Incoming::Notification { method, message } => {
                self.seen.note(&method, &message, &mut self.wire.findings);
                Ok(())
            }
        }
    }

    /// The answer `message` to `R`, as its type.
    fn typed<R: Rpc>(&mut self, message: &Value) -> Option<R::Answer> {
        match serde_json::from_value::<Response<R::Answer>>(message.clone()) {
            Ok(Response::Result { result, .. }) => Some(result),
            Ok(Response::Error { error, .. }) => {
                let detail = format!(
                    "{}: error {}: {}",
                    R::METHOD,
                    i32::from(error.code),
                    error.message
                );
                self.findings()
                    .add(FindingKind::Error, detail, Some(message));
                None
            }
            Err(error) => {
                let detail = format!("{}: the answer does not parse: {error}", R::METHOD);
                self.findings()
                    .add(FindingKind::Parse, detail, Some(message));
                None
            }
        }
    }

    /// Answers the daemon's question `id`: a permission by its allow-once option.
    fn asked(&mut self, id: RequestId, method: &str, message: &Value) -> Result<(), WireError> {
        self.seen.asks += 1;
        if method != CLIENT_METHOD_NAMES.session_request_permission {
            // Not a question this client answers: refused as ACP has a client refuse one.
            let refused: Result<Value, Error> = Err(Error::method_not_found());
            return self.wire.answer(id, method, refused);
        }
        if self.version() == Version::V1 {
            return self.asked_v1(id, method, message);
        }
        let asked =
            match serde_json::from_value::<RequestPermissionRequest>(message["params"].clone()) {
                Ok(asked) => asked,
                Err(error) => {
                    let detail = format!("{method}: {error}");
                    self.findings()
                        .add(FindingKind::Parse, detail, Some(message));
                    let refused: Result<Value, Error> = Err(Error::invalid_params());
                    return self.wire.answer(id, method, refused);
                }
            };
        let allow = asked
            .options
            .iter()
            .find(|option| option.kind == PermissionOptionKind::AllowOnce);
        let outcome = if let Some(allow) = allow {
            RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                allow.option_id.clone(),
            ))
        } else {
            let detail = format!("{method}: no allow_once option; the question was cancelled");
            self.findings()
                .add(FindingKind::Scenario, detail, Some(message));
            RequestPermissionOutcome::Cancelled(
                localixd_contracts::acp::CancelledPermissionOutcome::new(),
            )
        };
        let answer: Result<_, Error> = Ok(RequestPermissionResponse::new(outcome));
        self.wire.answer(id, method, answer)
    }
}

impl Client {
    /// A v1 permission (v1 schema `RequestPermissionRequest`: the tool call and the options),
    /// answered by its allow-once option in v1's types.
    fn asked_v1(&mut self, id: RequestId, method: &str, message: &Value) -> Result<(), WireError> {
        use acp_v1::{
            PermissionOptionKind, RequestPermissionOutcome, RequestPermissionRequest,
            RequestPermissionResponse, SelectedPermissionOutcome,
        };
        let asked =
            match serde_json::from_value::<RequestPermissionRequest>(message["params"].clone()) {
                Ok(asked) => asked,
                Err(error) => {
                    let detail = format!("{method}: {error}");
                    self.findings()
                        .add(FindingKind::Parse, detail, Some(message));
                    let refused: Result<Value, Error> = Err(Error::invalid_params());
                    return self.wire.answer(id, method, refused);
                }
            };
        let allow = asked
            .options
            .iter()
            .find(|option| option.kind == PermissionOptionKind::AllowOnce);
        let outcome = if let Some(allow) = allow {
            RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                allow.option_id.clone(),
            ))
        } else {
            let detail = format!("{method}: no allow_once option; the question was cancelled");
            self.findings()
                .add(FindingKind::Scenario, detail, Some(message));
            RequestPermissionOutcome::Cancelled
        };
        let answer: Result<_, Error> = Ok(RequestPermissionResponse::new(outcome));
        self.wire.answer(id, method, answer)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let stdin = self.wire.close();
        if let Some(child) = self.child.take()
            && !crate::stdio::stop(child, stdin, EXIT_WITHIN)
        {
            eprintln!(
                "live: daemon {} did not exit when stdin closed; killed",
                self.pid
            );
        }
    }
}
