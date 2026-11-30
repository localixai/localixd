//! A v1 client in front of the v2 core ([`ClientV1`]): its requests said as v2, the core's
//! answers, updates and questions said as v1. The prompt lifecycle is the one difference no field
//! rename covers (ACP v2 migration, "The new prompt lifecycle"): v1's `session/prompt` stays
//! pending for the whole turn, so the core's `{messageId}` answer is held back and the prompt is
//! answered with its stop reason when the core reports the session `idle`.

use crate::bound::Bounded;
use crate::caps::ClientCaps;
use crate::content;
use crate::ids::Ids;
use crate::init;
use crate::json::{self, Object};
use crate::session;
use crate::step::{Loss, Reason, Step};
use crate::updates_down::ClientSession;
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient};
use serde_json::Value;

/// Requests in flight on one connection, either way: far more than a client keeps open; past it
/// the oldest is forgotten and its answer passes unchanged.
pub(crate) const MAX_PENDING: usize = 4096;

/// Sessions one connection keeps state for: more than a client has open at once; past it the
/// oldest session's tool calls and options are forgotten.
pub(crate) const MAX_SESSIONS: usize = 256;
/// Subagent sessions a connection remembers (S6): the oldest named is forgotten past it.
pub(crate) const MAX_SUBAGENTS: usize = 1024;

/// What a request of the client was, to say the core's answer to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    /// `initialize`.
    Initialize,
    /// `session/new` (no session yet), `session/load` or `session/resume` of a session.
    Setup(Option<String>),
    /// `session/prompt` of a session, not yet inserted.
    Prompt(String),
    /// `session/set_mode`, said as `session/set_config_option`.
    SetMode(String),
    /// `session/set_config_option`.
    SetConfig(String),
    /// Anything whose answer passes as it is.
    Pass,
}

/// What a question of the core's to the client was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Question {
    /// `session/request_permission`, `elicitation/create`, or one of ours: answers pass.
    Put,
}

/// A v1 client in front of the v2 core: one per v1 connection.
#[derive(Debug, Clone)]
pub struct ClientV1 {
    pub(crate) caps: ClientCaps,
    pub(crate) ids: Ids,
    /// The client's requests the core has not answered.
    pub(crate) requests: Bounded<ReqId, Asked>,
    /// Prompts the core inserted → their session; answered at the session's next `idle`.
    pub(crate) inserted: Bounded<ReqId, String>,
    /// The core's questions put to the client.
    pub(crate) questions: Bounded<AskId, Question>,
    pub(crate) sessions: Bounded<String, ClientSession>,
    /// The sessions `subagent_update` named a subagent's own: what they say goes to a client
    /// that took `subagents`, and to no other.
    pub(crate) subagents: Bounded<String, ()>,
}

impl Default for ClientV1 {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientV1 {
    /// A translator for a new v1 connection.
    #[must_use]
    pub fn new() -> Self {
        Self {
            caps: ClientCaps::default(),
            ids: Ids::default(),
            requests: Bounded::new(MAX_PENDING),
            inserted: Bounded::new(MAX_PENDING),
            questions: Bounded::new(MAX_PENDING),
            sessions: Bounded::new(MAX_SESSIONS),
            subagents: Bounded::new(MAX_SUBAGENTS),
        }
    }

    /// A frame the v1 client sent → v2 frames for the core (`on`), answers straight back to the
    /// client in v1 (`back`).
    pub fn from_client(&mut self, frame: Inbound) -> Step<Inbound, ToClient> {
        match frame {
            Inbound::Request {
                req,
                method,
                params,
            } => self.request(req, &method, params),
            Inbound::Notification { method, params } => {
                let passes = matches!(method.as_str(), "session/cancel" | "$/cancel_request")
                    || method.starts_with('_');
                if passes {
                    Step::on(Inbound::Notification { method, params })
                } else {
                    Step::lost("notification", Reason::NotInVersion)
                }
            }
            Inbound::Answer { ask, result } => {
                self.questions.remove(&ask);
                Step::on(Inbound::Answer { ask, result })
            }
            Inbound::Closed => Step::on(Inbound::Closed),
        }
    }

    /// One request of the client's, said as v2 (ACP v2 migration, "Method changes").
    fn request(&mut self, req: ReqId, method: &str, params: Value) -> Step<Inbound, ToClient> {
        let mut lost = Vec::new();
        let session = json::text(&params, "sessionId").map(str::to_owned);
        let (v2, asked, params) = match method {
            "initialize" => match init::client_request(&params) {
                Ok((v2, caps)) => {
                    self.caps = caps;
                    ("initialize", Asked::Initialize, v2)
                }
                Err(error) => return answer_back(req, Err(error)),
            },
            "authenticate" => ("auth/login", Asked::Pass, params),
            "logout" => ("auth/logout", Asked::Pass, params),
            "session/new" => (
                "session/new",
                Asked::Setup(None),
                session::setup_up(&params, &mut lost),
            ),
            "session/load" => (
                "session/resume",
                Asked::Setup(session),
                session::load_up(&params, &mut lost),
            ),
            "session/resume" => (
                "session/resume",
                Asked::Setup(session),
                session::setup_up(&params, &mut lost),
            ),
            "session/list" | "session/delete" | "session/close" => (method, Asked::Pass, params),
            "session/prompt" => {
                let prompt =
                    content::blocks_up(params.get("prompt").unwrap_or(&Value::Null), &mut lost);
                if prompt.is_empty() {
                    return answer_back(req, Err(json::invalid_params("prompt")));
                }
                let mut map = json::object(params);
                map.insert("prompt".into(), prompt.into());
                (
                    "session/prompt",
                    Asked::Prompt(session.unwrap_or_default()),
                    Value::Object(map),
                )
            }
            "session/set_mode" => match self.set_mode(&params) {
                Some(v2) => (
                    "session/set_config_option",
                    Asked::SetMode(session.unwrap_or_default()),
                    v2,
                ),
                None => return answer_back(req, Err(json::invalid_params("modeId"))),
            },
            "session/set_config_option" => {
                let mut map = json::object(params);
                if json::text(&Value::Object(map.clone()), "type") != Some("boolean") {
                    map.insert("type".into(), "id".into());
                }
                (
                    "session/set_config_option",
                    Asked::SetConfig(session.unwrap_or_default()),
                    Value::Object(map),
                )
            }
            _ if method.starts_with('_') => {
                return Step::on(Inbound::Request {
                    req,
                    method: method.to_owned(),
                    params,
                });
            }
            _ => return answer_back(req, Err(json::method_not_found())),
        };
        if self.requests.insert(req, asked) {
            lost.push(Loss::new("request", Reason::OverBound));
        }
        Step::on(Inbound::Request {
            req,
            method: v2.to_owned(),
            params,
        })
        .with_lost(lost)
    }

    /// v1 `session/set_mode` as v2 `session/set_config_option` of the session's mode option
    /// ("Session modes become config options"); `None` when the session has none.
    fn set_mode(&self, params: &Value) -> Option<Value> {
        let id = json::text(params, "sessionId")?.to_owned();
        let options = &self.sessions.get(&id)?.options;
        let config = json::text(crate::config::mode_option(options)?, "configId")?;
        let mut map = Object::new();
        map.insert("sessionId".into(), id.into());
        map.insert("configId".into(), config.into());
        map.insert("type".into(), "id".into());
        map.insert("value".into(), json::get(params, "modeId")?.clone());
        json::carry(params, &mut map, "_meta");
        Some(Value::Object(map))
    }

    /// A v2 frame of the core's for the client → v1 frames for it (`on`), frames back to the
    /// core (`back`, v2 Inbound: e.g. an ask that cannot be put to a v1 client answered).
    pub fn to_client(&mut self, frame: ToClient) -> Step<ToClient, Inbound> {
        match frame {
            ToClient::Answer { req, result } => self.answer(req, result),
            ToClient::Notify { method, params } => self.notify(method, params),
            ToClient::Ask {
                ask,
                method,
                params,
            } => self.ask(ask, method, params),
            ToClient::Withdraw(ask) => {
                if self.questions.remove(&ask).is_some() {
                    Step::on(ToClient::Withdraw(ask))
                } else {
                    Step::default()
                }
            }
        }
    }

    /// The session's state, made when new.
    pub(crate) fn session(&mut self, id: &str, lost: &mut Vec<Loss>) -> &mut ClientSession {
        let (session, evicted) = self.sessions.entry(&id.to_owned(), ClientSession::default);
        if evicted {
            lost.push(Loss::new("session", Reason::OverBound));
        }
        session
    }
}

/// An answer straight back to the client.
fn answer_back(
    req: ReqId,
    result: Result<Value, localixd_contracts::acp::Error>,
) -> Step<Inbound, ToClient> {
    Step::back(ToClient::Answer { req, result })
}
