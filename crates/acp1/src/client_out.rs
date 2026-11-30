//! The core's frames for a v1 client: answers to its requests, `session/update`s, and the
//! questions the core puts to it, said as v1 (the other half of [`ClientV1`]).

use crate::asks;
use crate::client::{Asked, ClientV1, Question};
use crate::config;
use crate::init;
use crate::json::{self, Object, V1_STOP_REASONS};
use crate::ours;
use crate::session;
use crate::step::{Loss, Reason, Step};
use crate::updates_down;
use localixd_contracts::acp::Error;
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient};
use serde_json::{Value, json};

impl ClientV1 {
    /// The core's answer to a request of the client's.
    pub(crate) fn answer(
        &mut self,
        req: ReqId,
        result: Result<Value, Error>,
    ) -> Step<ToClient, Inbound> {
        let asked = self.requests.remove(&req).unwrap_or(Asked::Pass);
        let Ok(result) = result else {
            return Step::on(ToClient::Answer { req, result });
        };
        let mut lost = Vec::new();
        let mut on = Vec::new();
        let set_mode = matches!(asked, Asked::SetMode(_));
        match asked {
            Asked::Initialize => {
                let (answer, mut gone) = init::answer_down(&result);
                lost.append(&mut gone);
                on.push(ToClient::Answer {
                    req,
                    result: Ok(answer),
                });
            }
            Asked::Setup(id) => {
                let said = session::answer_down(&result, self.caps.booleans, &mut lost);
                let id = id.or_else(|| json::text(&result, "sessionId").map(str::to_owned));
                on.push(ToClient::Answer {
                    req,
                    result: Ok(said.answer),
                });
                if let Some(id) = id {
                    self.session(&id, &mut lost).options = said.options;
                    // A setup answer replaces the client's commands (v2 "Slash commands"); v1
                    // learns them from an update.
                    let update = json!({
                        "sessionUpdate": "available_commands_update",
                        "availableCommands": said.commands,
                    });
                    on.push(update_frame(&id, update));
                }
            }
            // Inserted: answered with its stop reason at the session's next `idle`.
            Asked::Prompt(id) => {
                if self.inserted.insert(req, id) {
                    lost.push(Loss::new("session/prompt", Reason::OverBound));
                }
            }
            Asked::SetMode(id) | Asked::SetConfig(id) => {
                let options = result
                    .get("configOptions")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let said = config::options_down(&options, self.caps.booleans, &mut lost);
                self.session(&id, &mut lost).options = options;
                if set_mode {
                    on.push(ToClient::Answer {
                        req,
                        result: Ok(json!({})),
                    });
                    let update =
                        json!({ "sessionUpdate": "config_option_update", "configOptions": said });
                    on.push(update_frame(&id, update));
                } else {
                    let mut answer = Object::new();
                    answer.insert("configOptions".into(), said.into());
                    json::carry(&result, &mut answer, "_meta");
                    on.push(ToClient::Answer {
                        req,
                        result: Ok(Value::Object(answer)),
                    });
                }
            }
            Asked::Pass => on.push(ToClient::Answer {
                req,
                result: Ok(result),
            }),
        }
        Step {
            on,
            back: Vec::new(),
            lost,
        }
    }

    /// A notification of the core's for the client.
    pub(crate) fn notify(
        &mut self,
        method: &'static str,
        params: Value,
    ) -> Step<ToClient, Inbound> {
        match method {
            "session/update" => self.update(&params),
            "elicitation/complete" if !self.caps.elicitation => {
                Step::lost("elicitation/complete", Reason::NoCapability)
            }
            _ => Step::on(ToClient::Notify { method, params }),
        }
    }

    /// A `session/update`: the prompts an `idle` ends answered, the update said as v1.
    fn update(&mut self, params: &Value) -> Step<ToClient, Inbound> {
        let mut lost = Vec::new();
        let id = json::text(params, "sessionId")
            .unwrap_or_default()
            .to_owned();
        let update = params.get("update").cloned().unwrap_or_default();
        let mut on = Vec::new();
        let idle = json::text(&update, "sessionUpdate") == Some("state_update")
            && json::text(&update, "state") == Some("idle");
        if idle {
            let outcome = stop(&update, &mut lost);
            let ended = self.inserted.take_where(|_, session| *session == id);
            for (req, _) in ended {
                on.push(ToClient::Answer {
                    req,
                    result: outcome.clone(),
                });
            }
        }
        let caps = self.caps;
        if json::text(&update, "sessionUpdate") == Some("subagent_update")
            && let Some(child) = json::text(&update, "sessionId")
        {
            self.subagents.insert(child.to_owned(), ());
        }
        if !caps.subagents && self.subagents.get(&id).is_some() {
            // A subagent's own session is said only to a client that took `subagents`.
            lost.push(Loss::new("subagents", Reason::NoCapability));
            return Step {
                on,
                back: Vec::new(),
                lost,
            };
        }
        if let Some(note) = ours::said(caps, params, &update) {
            // v1 has no update kind for it: ours says it to a client that took its marker (D3).
            on.push(note);
            return Step {
                on,
                back: Vec::new(),
                lost,
            };
        }
        let session = self.session(&id, &mut lost);
        for said in updates_down::update_down(session, caps, update, &mut lost) {
            let mut map = json::object(params.clone());
            map.insert("update".into(), said);
            on.push(ToClient::Notify {
                method: "session/update",
                params: Value::Object(map),
            });
        }
        Step {
            on,
            back: Vec::new(),
            lost,
        }
    }

    /// A question of the core's for the client.
    pub(crate) fn ask(
        &mut self,
        ask: AskId,
        method: &'static str,
        params: Value,
    ) -> Step<ToClient, Inbound> {
        let mut lost = Vec::new();
        let params = match method {
            "session/request_permission" => {
                let said = asks::permission_down(&params, self.caps, &mut self.ids, &mut lost);
                let Some(said) = said else {
                    let back = Inbound::Answer {
                        ask,
                        result: Ok(asks::cancelled()),
                    };
                    return Step::back(back).with_lost(lost);
                };
                said
            }
            // A client with no `elicitation` capability answers `-32601` ("Elicitation").
            "elicitation/create" if !self.caps.elicitation => {
                let back = Inbound::Answer {
                    ask,
                    result: Err(json::method_not_found()),
                };
                return Step::back(back)
                    .with_lost(vec![Loss::new("elicitation/create", Reason::NoCapability)]);
            }
            _ => params,
        };
        if self.questions.insert(ask, Question::Put) {
            lost.push(Loss::new("question", Reason::OverBound));
        }
        Step::on(ToClient::Ask {
            ask,
            method,
            params,
        })
        .with_lost(lost)
    }
}

/// A `session/update` for the client.
fn update_frame(session: &str, update: Value) -> ToClient {
    let mut params = Object::new();
    params.insert("sessionId".into(), session.into());
    params.insert("update".into(), update);
    ToClient::Notify {
        method: "session/update",
        params: Value::Object(params),
    }
}

/// What an `idle` update answers v1's pending prompts with ("Foreground signal" table): its stop
/// reason when v1 has it; `error` as a JSON-RPC error carrying the update's `error`; none, `null`
/// or an unknown one as `end_turn`. v2 lets an agent be idle without saying why and a client
/// cannot infer failure from it (v2 "The new prompt lifecycle", "Clients MUST recognize idle even
/// when the stop reason is omitted"), and v1 requires a reason: `end_turn` says the turn ended
/// without claiming a failure nobody reported.
fn stop(update: &Value, lost: &mut Vec<Loss>) -> Result<Value, Error> {
    match json::text(update, "stopReason") {
        Some("error") => Err(json::get(update, "error")
            .and_then(|error| serde_json::from_value::<Error>(error.clone()).ok())
            .unwrap_or_else(Error::internal_error)),
        Some(reason) if V1_STOP_REASONS.contains(&reason) => Ok(json!({ "stopReason": reason })),
        Some(_) | None => {
            if json::get(update, "stopReason").is_some() {
                lost.push(Loss::new("state_update.stopReason", Reason::UnknownValue));
            }
            Ok(json!({ "stopReason": "end_turn" }))
        }
    }
}
