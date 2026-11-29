//! One harness driven for `localixd harness check`, through the same adapters the daemon's shell
//! uses for it (`localixd-process` starts it at the head of its own group, `localixd-acp` carries
//! its frames over `localixd-transport`'s lines) and the same wire (`crate::versions`: ACP v2, or
//! v1 through the translator when it answers v1, D3), without the core: a check has no client,
//! session list or store to keep.

use std::collections::VecDeque;
use std::path::Path;

use localixd_acp::{Deliver, Inbound, Lines, Outbox, ToHarness};
use localixd_config::resolve::ResolvedHarness;
use localixd_contracts::ProtocolVersion;
use localixd_contracts::acp::{Error, Implementation, InitializeRequest};
use localixd_contracts::frame::AskId;
use localixd_harness::definition::Arg;
use localixd_process::{Finished, Launch, Launched, ProcessError, Program};
use localixd_transport::HARNESS_MESSAGE_BYTES;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::versions::HarnessWire;

/// How many frames from the harness wait before its connection waits (S6).
const HEARD: usize = 64;

/// Why a request to the harness got no result.
#[derive(Debug)]
pub(super) enum Failed {
    /// It answered with an error.
    Refused(Error),
    /// Its connection closed first.
    Closed,
}

/// Hands what the harness sends to the check.
#[derive(Clone)]
struct Heard(mpsc::Sender<Inbound>);

impl Deliver for Heard {
    async fn deliver(&self, frame: Inbound) -> bool {
        self.0.send(frame).await.is_ok()
    }
}

/// A harness started, its connection driven, its life awaited.
pub(super) struct Link {
    outbox: Outbox<ToHarness>,
    heard: mpsc::Receiver<Inbound>,
    stop: oneshot::Sender<()>,
    life: JoinHandle<Result<Finished, ProcessError>>,
    asked: u64,
    /// The version it speaks, chosen by its answer to `initialize`.
    wire: HarnessWire,
}

impl Link {
    /// Starts `harness` in `cwd` with exactly its argv and environment (S3).
    ///
    /// # Errors
    /// [`ProcessError`] when it does not start.
    pub(super) async fn start(
        harness: &ResolvedHarness,
        cwd: Option<&Path>,
    ) -> Result<Self, ProcessError> {
        let words: Vec<&str> = harness.argv.args().iter().map(Arg::as_str).collect();
        let (file, rest) = words
            .split_first()
            .map_or(("", &[][..]), |(first, rest)| (*first, rest));
        let mut program = Program::new(file).args(rest).env(&harness.env);
        if let Some(cwd) = cwd {
            program = program.cwd(cwd);
        }
        let Launched {
            stdin,
            stdout,
            life,
        } = localixd_process::launch(&Launch::new(program)).await?;
        let (sink, stream) = localixd_transport::over(stdout, stdin, HARNESS_MESSAGE_BYTES);
        let (outbox, inbox) = localixd_acp::outbox();
        let (said, heard) = mpsc::channel(HEARD);
        let driven = outbox.clone();
        tokio::spawn(async move {
            // How the connection ended is what the check hears: a close, or no answer.
            let _ended =
                localixd_acp::drive_harness(Lines::new(sink, stream), Heard(said), driven, inbox)
                    .await;
        });
        let (stop, stopped) = oneshot::channel::<()>();
        let life = tokio::spawn(life.run(async move { drop(stopped.await) }));
        Ok(Self {
            outbox,
            heard,
            stop,
            life,
            asked: 0,
            wire: HarnessWire::default(),
        })
    }

    /// Asks `initialize` as the daemon's core does (`core/src/harnesses/start.rs`): ACP v2, and
    /// the daemon as its client.
    pub(super) async fn initialize(&mut self) -> Result<Value, Failed> {
        let request = InitializeRequest::new(
            ProtocolVersion::V2,
            Implementation::new("localixd", env!("CARGO_PKG_VERSION")).title("Localix"),
        );
        let ask = self.next();
        self.ask(
            ToHarness::Initialize {
                ask,
                request: Box::new(request),
            },
            ask,
        )
        .await
    }

    /// Sends the request `method` and waits for its answer.
    pub(super) async fn request(
        &mut self,
        method: &'static str,
        params: Value,
    ) -> Result<Value, Failed> {
        let ask = self.next();
        self.ask(
            ToHarness::Request {
                ask,
                method,
                params,
            },
            ask,
        )
        .await
    }

    fn next(&mut self) -> AskId {
        self.asked = self.asked.saturating_add(1);
        AskId::new(self.asked)
    }

    /// Sends `frame` and waits for the answer to `ask`, both through the wire. A request of the
    /// harness meanwhile is answered by [`unasked`]: a check prompts nothing, so nothing is for a
    /// person.
    async fn ask(&mut self, frame: ToHarness, ask: AskId) -> Result<Value, Failed> {
        let mut heard: VecDeque<Inbound> = VecDeque::new();
        self.send(frame, &mut heard).await?;
        loop {
            let Some(frame) = heard.pop_front() else {
                let Some(frame) = self.heard.recv().await else {
                    return Err(Failed::Closed);
                };
                let step = self.wire.arrived(frame);
                heard.extend(step.on);
                for back in step.back {
                    self.send(back, &mut heard).await?;
                }
                continue;
            };
            match frame {
                Inbound::Answer {
                    ask: answered,
                    result,
                } if answered == ask => return result.map_err(Failed::Refused),
                Inbound::Request { req, method, .. } => {
                    let result = unasked(&method);
                    self.send(ToHarness::Answer { req, result }, &mut heard)
                        .await?;
                }
                Inbound::Answer { .. } | Inbound::Notification { .. } => {}
                Inbound::Closed => return Err(Failed::Closed),
            }
        }
    }

    /// Sends a frame through the wire; what the wire gives back at once is heard next.
    async fn send(
        &mut self,
        frame: ToHarness,
        heard: &mut VecDeque<Inbound>,
    ) -> Result<(), Failed> {
        let step = self.wire.sending(frame);
        heard.extend(step.back);
        for on in step.on {
            if self.outbox.send(on).await.is_err() {
                return Err(Failed::Closed);
            }
        }
        Ok(())
    }

    /// Closes the connection and stops the harness's group (SIGTERM, SIGKILL after the grace);
    /// how it ended, when that could be learned.
    pub(super) async fn close(self) -> Option<Finished> {
        // The connection may be gone already; the stop is what matters.
        let _gone = self.outbox.close().await;
        let _ended_already = self.stop.send(());
        self.life.await.ok()?.ok()
    }
}

/// What a check answers a request of the harness: a permission and a form are cancelled, ACP's
/// outcome for a question nobody will answer; any other request is not one a check serves.
fn unasked(method: &str) -> Result<Value, Error> {
    match method {
        "session/request_permission" => Ok(json!({ "outcome": { "outcome": "cancelled" } })),
        "elicitation/create" => Ok(json!({ "action": "cancel" })),
        _ => Err(Error::method_not_found().data("localixd harness check answers no request")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::unasked;

    #[test]
    fn a_permission_and_a_form_are_cancelled_and_nothing_else_is_served() {
        assert_eq!(
            unasked("session/request_permission").ok(),
            Some(json!({ "outcome": { "outcome": "cancelled" } }))
        );
        assert_eq!(
            unasked("elicitation/create").ok(),
            Some(json!({ "action": "cancel" }))
        );
        assert!(unasked("fs/read_text_file").is_err());
    }
}
