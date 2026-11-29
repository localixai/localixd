//! A v1 harness behind the v2 core ([`HarnessV1`]): the core's requests said as v1, the
//! harness's answers, updates and questions said as v2. A prompt is the lifecycle difference
//! (ACP v2 migration, "The new prompt lifecycle"): v2's insertion (the user message, the
//! `{messageId}` answer, `running`) is said to the core at once, in the order a v2 agent says it
//! (the testkit's fake agent, `crates/testkit/src/agent/turn.rs`), and v1's answer at the turn's
//! end becomes the `idle` update.

use crate::asks;
use crate::bound::Bounded;
use crate::caps::HarnessCaps;
use crate::client::{MAX_PENDING, MAX_SESSIONS};
use crate::content;
use crate::ids::{Ids, Made};
use crate::init;
use crate::json::{self, Object};
use crate::step::{Loss, Reason, Step};
use crate::updates_up::HarnessSession;
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToHarness};
use serde_json::{Value, json};

/// Why a harness's answer to `initialize` is not a v1 one the translator can drive.
#[derive(Debug, thiserror::Error)]
pub enum Unsayable {
    /// The answer names another version than 1.
    #[error("the answer to initialize does not select ACP v1")]
    NotV1,
    /// The answer is not of v1's `InitializeResponse` shape.
    #[error("the answer to initialize is not a v1 InitializeResponse")]
    Malformed(#[source] serde_json::Error),
}

/// What a request of the core's to the harness was, to say the harness's answer to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sent {
    /// `session/prompt`: its session and the user message id given the core.
    Prompt(String),
    /// `session/new` (no session yet) or a resume said as `session/load` (`replay`) or
    /// `session/resume`.
    Setup {
        /// The session resumed.
        session: Option<String>,
        /// Whether the answer ends a resume, and with a replay.
        resume: Option<bool>,
    },
    /// `session/set_config_option` of the mode option made from `modes`, said as
    /// `session/set_mode`; the value set.
    SetMode(String, Value),
    /// `session/set_config_option`.
    SetConfig(String),
    /// Anything whose answer passes as it is.
    Pass,
}

/// What a request of the harness's was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Taken {
    /// `session/request_permission`.
    Permission,
    /// `elicitation/create`.
    Elicitation,
    /// One of the harness's own: the answer passes.
    Pass,
}

/// A v1 harness behind the v2 core: one per harness process that answered v1.
#[derive(Debug, Clone)]
pub struct HarnessV1 {
    pub(crate) caps: HarnessCaps,
    pub(crate) ids: Ids,
    /// The core's requests the harness has not answered.
    pub(crate) sent: Bounded<AskId, Sent>,
    /// The harness's requests the core has not answered.
    pub(crate) taken: Bounded<ReqId, Taken>,
    pub(crate) sessions: Bounded<String, HarnessSession>,
}

impl HarnessV1 {
    /// Made from the harness's v1 answer to `initialize`; gives the v2 answer the core reads
    /// (`InitializeResponse` v2: `protocolVersion: 2`, required `info`, `capabilities`,
    /// `authMethods`, `_meta` kept).
    ///
    /// # Errors
    ///
    /// [`Unsayable`] when the answer is not a v1 `InitializeResponse`.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the API the shell wires against takes the answer by value, as it owns it"
    )]
    pub fn new(answer: Value) -> Result<(Self, Value), Unsayable> {
        if answer.get("protocolVersion").and_then(Value::as_u64) != Some(1) {
            return Err(Unsayable::NotV1);
        }
        let (v2, caps) = init::harness_answer(&answer).map_err(Unsayable::Malformed)?;
        let codec = Self {
            caps,
            ids: Ids::default(),
            sent: Bounded::new(MAX_PENDING),
            taken: Bounded::new(MAX_PENDING),
            sessions: Bounded::new(MAX_SESSIONS),
        };
        Ok((codec, v2))
    }

    /// A v2 frame of the core's for the harness → v1 frames for it (`on`), v2 frames back to the
    /// core (`back`: synthesized answers and updates).
    pub fn to_harness(&mut self, frame: ToHarness) -> Step<ToHarness, Inbound> {
        match frame {
            ToHarness::Initialize { .. } => Step::on(frame),
            ToHarness::Request {
                ask,
                method,
                params,
            } => self.request(ask, method, params),
            ToHarness::Notify { method, params } => {
                let passes = matches!(method, "session/cancel" | "$/cancel_request")
                    || method.starts_with('_');
                if passes {
                    Step::on(ToHarness::Notify { method, params })
                } else {
                    Step::lost("notification", Reason::NotInVersion)
                }
            }
            ToHarness::Answer { req, result } => {
                let taken = self.taken.remove(&req).unwrap_or(Taken::Pass);
                let mut lost = Vec::new();
                let result = result.map(|result| match taken {
                    Taken::Permission => asks::outcome_down(result),
                    Taken::Elicitation => asks::elicitation_answer_down(result, &mut lost),
                    Taken::Pass => result,
                });
                Step::on(ToHarness::Answer { req, result }).with_lost(lost)
            }
        }
    }

    /// One request of the core's, said as v1; what the harness cannot do answered back.
    fn request(
        &mut self,
        ask: AskId,
        method: &'static str,
        params: Value,
    ) -> Step<ToHarness, Inbound> {
        let mut lost = Vec::new();
        let session = json::text(&params, "sessionId").map(str::to_owned);
        let refuse = |error| {
            Step::back(Inbound::Answer {
                ask,
                result: Err(error),
            })
        };
        let (v1, sent, params): (&'static str, Sent, Value) = match method {
            "initialize" => (method, Sent::Pass, params),
            "auth/login" => ("authenticate", Sent::Pass, params),
            "auth/logout" if self.caps.logout => ("logout", Sent::Pass, params),
            "session/list" if self.caps.list => (method, Sent::Pass, params),
            "session/delete" if self.caps.delete => (method, Sent::Pass, params),
            "session/close" if self.caps.close => (method, Sent::Pass, params),
            // v2's close "cancels ongoing work like session/cancel" ("Method changes"): a harness
            // without close is sent that, and the core answered.
            "session/close" => {
                let mut cancel = Object::new();
                json::carry(&params, &mut cancel, "sessionId");
                let mut step = Step::on(ToHarness::Notify {
                    method: "session/cancel",
                    params: Value::Object(cancel),
                });
                step.back.push(Inbound::Answer {
                    ask,
                    result: Ok(json!({})),
                });
                return step;
            }
            "session/new" => {
                let sent = Sent::Setup {
                    session: None,
                    resume: None,
                };
                (method, sent, crate::session::setup_down(&params, &mut lost))
            }
            "session/resume" => {
                let replay = params.get("replayFrom").filter(|replay| !replay.is_null());
                // No silent fallback between the two (v2 session setup, "replayFrom": an
                // unsupported cursor is `-32602`).
                let v1 = match replay.map(|replay| json::text(replay, "type")) {
                    None if self.caps.resume => "session/resume",
                    Some(Some("start")) if self.caps.load => "session/load",
                    Some(_) | None => return refuse(json::invalid_params("replayFrom")),
                };
                let sent = Sent::Setup {
                    session,
                    resume: Some(replay.is_some()),
                };
                (v1, sent, crate::session::setup_down(&params, &mut lost))
            }
            "session/prompt" => return self.prompt(ask, params),
            "session/set_config_option" => match self.set_config(&params) {
                Ok((v1, sent, params)) => (v1, sent, params),
                Err(error) => return refuse(error),
            },
            _ if method.starts_with('_') => (method, Sent::Pass, params),
            // v2 methods v1 lacks (`tool_call/cancel`, `terminal/cancel`, `session/options`, ...)
            // and those the harness did not advertise.
            _ => return refuse(json::method_not_found()),
        };
        if self.sent.insert(ask, sent) {
            lost.push(Loss::new("request", Reason::OverBound));
        }
        Step::on(ToHarness::Request {
            ask,
            method: v1,
            params,
        })
        .with_lost(lost)
    }

    /// The core's prompt: on to the harness as v1, its insertion said back at once.
    fn prompt(&mut self, ask: AskId, params: Value) -> Step<ToHarness, Inbound> {
        let mut lost = Vec::new();
        let id = json::text(&params, "sessionId")
            .unwrap_or_default()
            .to_owned();
        let original = params.get("prompt").cloned().unwrap_or_default();
        let prompt = content::blocks_down(&original, &mut lost);
        if prompt.is_empty() {
            let back = Inbound::Answer {
                ask,
                result: Err(json::invalid_params("prompt")),
            };
            return Step::back(back).with_lost(lost);
        }
        let mut map = json::object(params);
        if map
            .remove("idempotencyKey")
            .is_some_and(|key| !key.is_null())
        {
            lost.push(Loss::new(
                "session/prompt.idempotencyKey",
                Reason::IdempotencyKey,
            ));
        }
        map.insert("prompt".into(), prompt.into());
        let message = self.ids.make(Made::User);
        self.session(&id, &mut lost).turn();
        if self.sent.insert(ask, Sent::Prompt(id.clone())) {
            lost.push(Loss::new("request", Reason::OverBound));
        }
        let user =
            json!({ "sessionUpdate": "user_message", "messageId": message, "content": original });
        let running = json!({ "sessionUpdate": "state_update", "state": "running" });
        Step {
            on: vec![ToHarness::Request {
                ask,
                method: "session/prompt",
                params: Value::Object(map),
            }],
            back: vec![
                update(&id, user),
                Inbound::Answer {
                    ask,
                    result: Ok(json!({ "messageId": message })),
                },
                update(&id, running),
            ],
            lost,
        }
    }

    /// The session's state, made when new.
    pub(crate) fn session(&mut self, id: &str, lost: &mut Vec<Loss>) -> &mut HarnessSession {
        let (session, evicted) = self.sessions.entry(&id.to_owned(), HarnessSession::default);
        if evicted {
            lost.push(Loss::new("session", Reason::OverBound));
        }
        session
    }
}

/// A `session/update` for the core.
pub(crate) fn update(session: &str, update: Value) -> Inbound {
    let mut params = Object::new();
    params.insert("sessionId".into(), session.into());
    params.insert("update".into(), update);
    Inbound::Notification {
        method: "session/update".to_owned(),
        params: Value::Object(params),
    }
}
