//! The pool's calls on the world: a harness started on first use and asked `initialize`, what is
//! asked meanwhile queued in order, its answer making it ready or refused, its stop and its end,
//! a process let go at once (refused, idle) while its end is still to come.

use localixd_contracts::ProtocolVersion;
use localixd_contracts::acp::{
    ClientAuthCapabilities, ClientCapabilities, ElicitationCapabilities,
    ElicitationFormCapabilities, ElicitationUrlCapabilities, Error, Implementation,
    InitializeRequest, TerminalAuthCapabilities,
};
use localixd_contracts::frame::{AskId, ToHarness};
use localixd_contracts::ids::HarnessId;
use serde_json::Value;

use localixd_contracts::ext::harnesses::HarnessStateKind;

use super::{Event, Phase, Queued, Running, Waiting, states};
use crate::HarnessConn;
use crate::effect::{Effect, Spawn};
use crate::machine;
use crate::world::{Dest, World};

impl World {
    /// Sends a harness a request, starting it first when it is not running; its answer reaches
    /// the family `waiting` names.
    ///
    /// # Errors
    /// `-32602` when no such harness is known, it cannot run here, it was refused for speaking
    /// a version the daemon does not, or the daemon is ending.
    pub fn ask_harness(
        &mut self,
        harness: &HarnessId,
        method: &'static str,
        params: Value,
        waiting: machine::Waiting,
    ) -> Result<AskId, Error> {
        let conn = self.started(harness)?;
        let ask = self.ask(waiting, Dest::Harness(conn));
        self.send_or_queue(
            harness,
            Queued::Request {
                ask,
                method,
                params,
            },
        );
        Ok(ask)
    }

    /// Sends a running (or starting) harness a notification; one not running is not started for
    /// it, and nothing is sent.
    pub fn notify_harness(&mut self, harness: &HarnessId, method: &'static str, params: Value) {
        if self.pool.running.contains_key(harness) {
            self.send_or_queue(harness, Queued::Notify { method, params });
        }
    }

    /// The connection of `harness`'s process, started (and asked `initialize`) when none runs.
    pub(super) fn started(&mut self, harness: &HarnessId) -> Result<HarnessConn, Error> {
        if let Some(running) = self.pool.running.get(harness) {
            return match running.phase {
                Phase::Waiting(_) | Phase::Starting(_) | Phase::Ready => Ok(running.conn),
                Phase::Stopping => Err(states::stopping(harness)),
            };
        }
        if let Some(refused) = self.pool.refusal(harness, self.now) {
            return Err(refused);
        }
        let conn = HarnessConn::new(self.pool.next_conn);
        self.pool.next_conn = self.pool.next_conn.saturating_add(1);
        // A process let go is still ending: this one starts once it has, never beside it.
        let ending = self.pool.by_conn.values().any(|alive| alive == harness);
        let phase = if ending {
            Phase::Waiting(Vec::new())
        } else {
            self.launch(harness, conn);
            Phase::Starting(Vec::new())
        };
        self.pool
            .running
            .insert(harness.clone(), Running { conn, phase });
        Ok(conn)
    }

    /// Starts `harness`'s process as `conn` and asks it `initialize`.
    fn launch(&mut self, harness: &HarnessId, conn: HarnessConn) {
        let Some(launch) = self
            .pool
            .entry(harness)
            .and_then(|entry| entry.launch.clone())
        else {
            return;
        };
        self.out.push(Effect::Spawn(Box::new(Spawn {
            conn,
            harness: harness.clone(),
            argv: launch.argv,
            env: launch.env,
        })));
        let ask = self.ask(
            machine::Waiting::Pool(Waiting::Initialize(conn)),
            Dest::Harness(conn),
        );
        // What the daemon, a client of the harness, takes of it: forms and links, put to the
        // session's watchers that take them (`sessions/asks.rs`) or to the client a request was
        // made for (`sessions/tied.rs`); terminal sign-in methods, which a client runs itself
        // (`sign_in.rs`); no file system and no terminal of a client (S3).
        let elicitation = ElicitationCapabilities::new()
            .form(ElicitationFormCapabilities::new())
            .url(ElicitationUrlCapabilities::new());
        let auth = ClientAuthCapabilities::new().terminal(TerminalAuthCapabilities::new());
        let request = InitializeRequest::new(
            ProtocolVersion::V2,
            Implementation::new("localixd", self.version.clone()).title("Localix"),
        )
        .capabilities(
            ClientCapabilities::new()
                .elicitation(elicitation)
                .auth(auth),
        );
        self.send_harness(
            conn,
            ToHarness::Initialize {
                ask,
                request: Box::new(request),
            },
        );
        self.pool.by_conn.insert(conn, harness.clone());
    }

    /// A process of `harness` ended: the one waiting for it starts now, if none other still
    /// ends.
    pub(super) fn launch_waiting(&mut self, harness: &HarnessId) {
        if self.pool.by_conn.values().any(|alive| alive == harness) {
            return;
        }
        let Some(running) = self.pool.running.get_mut(harness) else {
            return;
        };
        let Phase::Waiting(queue) = &mut running.phase else {
            return;
        };
        running.phase = Phase::Starting(std::mem::take(queue));
        let conn = running.conn;
        self.launch(harness, conn);
    }

    fn send_or_queue(&mut self, harness: &HarnessId, frame: Queued) {
        let Some(running) = self.pool.running.get_mut(harness) else {
            return;
        };
        match &mut running.phase {
            Phase::Waiting(queue) | Phase::Starting(queue) => queue.push(frame),
            Phase::Ready => {
                let conn = running.conn;
                self.send_harness(conn, sent(frame));
            }
            Phase::Stopping => {}
        }
    }

    /// A harness answered `initialize`: v2 makes it ready and sends what waited; anything else
    /// stops it, and what waited is failed by its end. The version it says of itself (`info`) is
    /// its version found when no version call found one (`_ai.localix/harnesses/list`).
    pub(crate) fn initialized(&mut self, conn: HarnessConn, result: Result<Value, Error>) {
        let Some(harness) = self.pool.by_conn.get(&conn).cloned() else {
            return;
        };
        let Some(running) = self
            .pool
            .running
            .get_mut(&harness)
            .filter(|running| running.conn == conn)
        else {
            return;
        };
        match result {
            Ok(answer) => {
                let queue = match std::mem::replace(&mut running.phase, Phase::Ready) {
                    Phase::Starting(queue) => queue,
                    Phase::Waiting(_) | Phase::Ready | Phase::Stopping => Vec::new(),
                };
                self.pool
                    .capabilities
                    .insert(harness.clone(), answer["capabilities"].clone());
                let methods = super::sign_in::methods(&answer, self.pool.entry(&harness));
                let signs_in = self.pool.signs_in(&harness, methods);
                let said = serde_json::from_value::<Implementation>(answer["info"].clone());
                let learned = self.pool.said.contains_key(&harness);
                if let (Ok(said), Some(entry)) = (said, self.pool.entry_mut(&harness))
                    && (entry.checked.found.is_none() || learned)
                {
                    let argv = entry.launch.as_ref().map(|launch| launch.argv.clone());
                    entry.checked.found = Some(said.version.clone());
                    (self.pool.said)
                        .insert(harness.clone(), (argv.unwrap_or_default(), said.version));
                }
                for frame in queue {
                    self.send_harness(conn, sent(frame));
                }
                if signs_in {
                    self.emit(machine::Event::Pool(Event::SignIn(harness.clone())));
                }
                self.emit(machine::Event::Pool(Event::Ready(harness)));
            }
            Err(error) => {
                let code = i32::from(error.code);
                self.log(
                    crate::Log::new(crate::Level::Warn, "harness.initialize_failed")
                        .with("harness", harness.as_str())
                        .with("code", code),
                );
                let now = self.now;
                self.pool.ended_at(&harness, now);
                self.emit(machine::Event::Pool(Event::NotStarted(harness.clone())));
                let refusal = if code == localixd_contracts::frame::LOWER_VERSION {
                    self.unsupported(&harness)
                } else {
                    self.pool.entry(&harness).map(states::did_not_start)
                };
                self.let_go(
                    &harness,
                    &refusal.unwrap_or_else(|| states::unknown(&harness)),
                );
            }
        }
    }

    /// The harness answered in an ACP version the daemon does not speak (the shell's wire says
    /// it with `LOWER_VERSION`): its state is `unsupported` from now on (D3),
    /// and the refusal every use of it gets.
    fn unsupported(&mut self, harness: &HarnessId) -> Option<Error> {
        let entry = self.pool.entry_mut(harness)?;
        entry.summary.state = HarnessStateKind::Unsupported;
        let argv = entry.launch.as_ref().map(|launch| launch.argv.clone());
        let refusal = states::of_state(entry);
        self.pool
            .unsupported
            .insert(harness.clone(), argv.unwrap_or_default());
        self.emit(machine::Event::Pool(Event::Unsupported(harness.clone())));
        refusal
    }
}

fn sent(frame: Queued) -> ToHarness {
    match frame {
        Queued::Request {
            ask,
            method,
            params,
        } => ToHarness::Request {
            ask,
            method,
            params,
        },
        Queued::Notify { method, params } => ToHarness::Notify { method, params },
    }
}
