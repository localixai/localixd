//! A v1 harness's frames for the core: its answers to the core's requests, its updates and its
//! questions, said as v2 (the other half of [`HarnessV1`]).

use crate::asks;
use crate::config::{self, MODE_ID};
use crate::harness::{HarnessV1, Sent, Taken, update};
use crate::json::{self, Object};
use crate::session;
use crate::step::{Loss, Reason, Step};
use crate::updates_up;
use localixd_contracts::acp::Error;
use localixd_contracts::frame::{AskId, Inbound, ToHarness};
use serde_json::{Value, json};

impl HarnessV1 {
    /// A frame the v1 harness sent → v2 frames for the core (`on`), v1 answers straight back to
    /// the harness (`back`).
    pub fn from_harness(&mut self, frame: Inbound) -> Step<Inbound, ToHarness> {
        match frame {
            Inbound::Request {
                req,
                method,
                params,
            } => {
                let mut lost = Vec::new();
                let (taken, params) = match method.as_str() {
                    "session/request_permission" => {
                        let Some(params) = asks::permission_up(&params, &mut lost) else {
                            let back = ToHarness::Answer {
                                req,
                                result: Ok(asks::cancelled()),
                            };
                            return Step::back(back).with_lost(lost);
                        };
                        (Taken::Permission, params)
                    }
                    "elicitation/create" => {
                        (Taken::Elicitation, asks::elicitation_up(params, &mut lost))
                    }
                    own if own.starts_with('_') => (Taken::Pass, params),
                    // The client's file system and terminals: the daemon offers a harness neither
                    // (S3), and v2 has none ("Client file system and terminal execution removed").
                    _ => {
                        let back = ToHarness::Answer {
                            req,
                            result: Err(json::method_not_found()),
                        };
                        return Step::back(back);
                    }
                };
                if self.taken.insert(req, taken) {
                    lost.push(Loss::new("request", Reason::OverBound));
                }
                Step::on(Inbound::Request {
                    req,
                    method,
                    params,
                })
                .with_lost(lost)
            }
            Inbound::Notification { method, params } if method == "session/update" => {
                let mut lost = Vec::new();
                let id = json::text(&params, "sessionId")
                    .unwrap_or_default()
                    .to_owned();
                let change = params.get("update").cloned().unwrap_or_default();
                let mut ids = std::mem::take(&mut self.ids);
                let said = updates_up::update_up(
                    self.session(&id, &mut lost),
                    &mut ids,
                    change,
                    &mut lost,
                );
                self.ids = ids;
                let Some(said) = said else {
                    return Step::default().with_lost(lost);
                };
                let mut map = json::object(params);
                map.insert("update".into(), said);
                let frame = Inbound::Notification {
                    method,
                    params: Value::Object(map),
                };
                Step::on(frame).with_lost(lost)
            }
            Inbound::Notification { method, params } => {
                let passes = matches!(method.as_str(), "elicitation/complete" | "$/cancel_request")
                    || method.starts_with('_');
                if passes {
                    Step::on(Inbound::Notification { method, params })
                } else {
                    Step::lost("notification", Reason::NotInVersion)
                }
            }
            Inbound::Answer { ask, result } => self.answered(ask, result),
            Inbound::Closed => Step::on(Inbound::Closed),
        }
    }

    /// The core's `session/set_config_option` as v1: of the mode option made from `modes`, v1's
    /// `session/set_mode`; else v1's form, a bare `value` for `type: "id"` and `type: "boolean"`
    /// kept (`v1.schema.json` `$defs/SetSessionConfigOptionRequest`).
    pub(crate) fn set_config(&self, params: &Value) -> Result<(&'static str, Sent, Value), Error> {
        let id = json::text(params, "sessionId")
            .unwrap_or_default()
            .to_owned();
        let value = params.get("value").cloned().unwrap_or_default();
        let kind = json::text(params, "type");
        let modes = self.sessions.get(&id).is_some_and(|session| session.modes);
        let mut map = Object::new();
        json::carry(params, &mut map, "sessionId");
        if modes && json::text(params, "configId") == Some(MODE_ID) {
            if kind != Some("id") {
                return Err(json::invalid_params("type"));
            }
            map.insert("modeId".into(), value.clone());
            json::carry(params, &mut map, "_meta");
            return Ok((
                "session/set_mode",
                Sent::SetMode(id, value),
                Value::Object(map),
            ));
        }
        json::carry(params, &mut map, "configId");
        match kind {
            Some("id") => {}
            Some("boolean") => {
                map.insert("type".into(), "boolean".into());
            }
            Some(_) | None => return Err(json::invalid_params("type")),
        }
        map.insert("value".into(), value);
        json::carry(params, &mut map, "_meta");
        Ok((
            "session/set_config_option",
            Sent::SetConfig(id),
            Value::Object(map),
        ))
    }

    /// The harness's answer to a request of the core's.
    fn answered(&mut self, ask: AskId, result: Result<Value, Error>) -> Step<Inbound, ToHarness> {
        let sent = self.sent.remove(&ask).unwrap_or(Sent::Pass);
        let mut lost = Vec::new();
        let mut on = Vec::new();
        match (sent, result) {
            // The turn's end: v1's answer as the `idle` update ("Foreground signal" table), and
            // no second answer to the prompt.
            (Sent::Prompt(id), result) => on.push(self.turn_ended(&id, result, &mut lost)),
            (
                Sent::Setup {
                    session: id,
                    resume,
                },
                Ok(answer),
            ) => {
                self.set_up(ask, id, resume, &answer, &mut on, &mut lost);
            }
            (Sent::SetMode(id, value), Ok(_)) => {
                let state = self.session(&id, &mut lost);
                config::set_value(&mut state.options, MODE_ID, value);
                let options = state.options.clone();
                on.push(Inbound::Answer {
                    ask,
                    result: Ok(json!({ "configOptions": options })),
                });
            }
            (Sent::SetConfig(id), Ok(answer)) => {
                let mut options = config::options_up(
                    answer.get("configOptions").unwrap_or(&Value::Null),
                    &mut lost,
                );
                let state = self.session(&id, &mut lost);
                if state.modes && config::mode_option(&options).is_none() {
                    let made = state
                        .options
                        .iter()
                        .find(|option| json::text(option, "configId") == Some(MODE_ID))
                        .cloned();
                    options.extend(made);
                }
                state.options.clone_from(&options);
                let mut said = Object::new();
                said.insert("configOptions".into(), options.into());
                json::carry(&answer, &mut said, "_meta");
                on.push(Inbound::Answer {
                    ask,
                    result: Ok(Value::Object(said)),
                });
            }
            (Sent::Setup { .. } | Sent::SetMode(..) | Sent::SetConfig(_) | Sent::Pass, result) => {
                on.push(Inbound::Answer { ask, result });
            }
        }
        Step {
            on,
            back: Vec::new(),
            lost,
        }
    }

    /// v1's answer at the end of a turn as v2's `idle` update.
    fn turn_ended(
        &mut self,
        id: &str,
        result: Result<Value, Error>,
        lost: &mut Vec<Loss>,
    ) -> Inbound {
        self.session(id, lost).turn();
        let mut idle = Object::new();
        idle.insert("sessionUpdate".into(), "state_update".into());
        idle.insert("state".into(), "idle".into());
        match result {
            Ok(answer) => {
                let reason = answer.get("stopReason").cloned().unwrap_or_default();
                idle.insert("stopReason".into(), reason);
                json::carry(&answer, &mut idle, "usage");
                json::carry(&answer, &mut idle, "_meta");
            }
            Err(error) => {
                idle.insert("stopReason".into(), "error".into());
                idle.insert(
                    "error".into(),
                    serde_json::to_value(error).unwrap_or_default(),
                );
            }
        }
        update(id, Value::Object(idle))
    }

    /// v1's answer to a setup request as v2's: the session's options kept; a resume ends with the
    /// replay's marker (load only) and a current-state snapshot before its answer (v2 "Session
    /// states": every successful resume is preceded by one).
    fn set_up(
        &mut self,
        ask: AskId,
        id: Option<String>,
        resume: Option<bool>,
        answer: &Value,
        on: &mut Vec<Inbound>,
        lost: &mut Vec<Loss>,
    ) {
        let id = id.or_else(|| json::text(answer, "sessionId").map(str::to_owned));
        let commands = id
            .as_ref()
            .and_then(|id| self.sessions.get(id))
            .map(|session| session.commands.clone());
        let (said, options, made) = session::answer_up(answer, commands.as_ref(), lost);
        if let Some(id) = &id {
            let state = self.session(id, lost);
            state.set_options(options, made.is_some());
            state.turn();
            if let Some(replay) = resume {
                if replay {
                    on.push(update(id, json!({ "sessionUpdate": "replay_complete" })));
                }
                on.push(update(
                    id,
                    json!({ "sessionUpdate": "state_update", "state": "idle" }),
                ));
            }
        }
        on.push(Inbound::Answer {
            ask,
            result: Ok(said),
        });
    }
}
