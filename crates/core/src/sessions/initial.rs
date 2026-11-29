//! `session/new`'s initial `configOptions` (unstable ACP v2, advertised under `session.options`):
//! applied in list order once the harness has made the session, "as if the Client had called
//! `session/set_config_option` for each entry after the session was set up", before the answer,
//! whose options are the values the session then has. An entry whose `configId` the session does
//! not have, whose `type` does not match, or whose value it does not offer is ignored, as ACP asks
//! of an agent; so is one the harness refuses. The daemon's picker (`model`, `<harness>/<model>`)
//! is set as the harness's own model option; a model of another harness is not offered here (the
//! session starts in the harness `_meta` picked) and is ignored. Each entry goes to the harness as
//! `session/set_config_option`, so a harness that has no initial values of its own takes them too.

use localixd_contracts::ids::HarnessId;
use serde_json::{Value, json};

use super::{Sessions, Wait, Waiting, picker, remade};
use crate::World;
use crate::effect::{Level, Log};
use crate::machine::{self, Caller};

/// A new session on its way: who asked, its harness, folder and MCP servers.
pub(super) type Making = (Caller, HarnessId, String, Value);

impl Sessions {
    /// Applies the next initial value the session takes, or, with none left, goes on as any made
    /// session does (`made`).
    pub(super) fn apply_initial(
        world: &mut World,
        making: Making,
        made: Value,
        mut rest: Vec<Value>,
    ) {
        while !rest.is_empty() {
            let entry = rest.remove(0);
            let Some((config, kind, value)) = applicable(&making.1, &made["configOptions"], &entry)
            else {
                world.log(Log::new(Level::Debug, "session.initial_option_ignored"));
                continue;
            };
            let params = json!({ "sessionId": made["sessionId"], "configId": config, "type": kind, "value": value });
            let harness = making.1.clone();
            let waiting = Wait::Initial {
                making: Box::new(making.clone()),
                made: made.clone(),
                rest: rest.clone(),
            };
            let waiting = machine::Waiting::Sessions(Waiting(waiting));
            if world
                .ask_harness(&harness, "session/set_config_option", params, waiting)
                .is_ok()
            {
                return;
            }
        }
        Self::made(world, making, made);
    }

    /// The harness set an initial value, or refused it (ignored): the next one is applied.
    pub(super) fn initial_set(
        world: &mut World,
        (making, mut made, rest): (Making, Value, Vec<Value>),
        result: Result<Value, localixd_contracts::acp::Error>,
    ) {
        match result {
            Ok(set) => {
                if let Some(options) = set
                    .get("configOptions")
                    .filter(|options| options.is_array())
                {
                    made["configOptions"] = options.clone();
                }
            }
            Err(error) => world.log(
                Log::new(Level::Debug, "session.initial_option_refused")
                    .with("code", i32::from(error.code)),
            ),
        }
        Self::apply_initial(world, making, made, rest);
    }
}

/// The `session/set_config_option` an entry stands for in a session made with `options`: its
/// option, the value's type and the value; none when the session would not take it.
fn applicable(
    harness: &HarnessId,
    options: &Value,
    entry: &Value,
) -> Option<(Value, &'static str, Value)> {
    let options = options.as_array().map_or(&[][..], Vec::as_slice);
    let (config, value) = if entry["configId"] == picker::PICKER_ID
        && let Some(picked) = entry["value"].as_str()
    {
        let (of, model) = picker::split(picked);
        if of != harness.as_str() {
            return None;
        }
        let option = picker::model_option(options)?;
        (option["configId"].clone(), Value::from(model?))
    } else {
        (entry["configId"].clone(), entry["value"].clone())
    };
    let option = options.iter().find(|option| option["configId"] == config)?;
    let kind = match (option["type"].as_str()?, entry["type"].as_str()?) {
        ("select", "id") if remade::offered(option, &value) => "id",
        ("boolean", "boolean") if value.is_boolean() => "boolean",
        _ => return None,
    };
    Some((config, kind, value))
}

#[cfg(test)]
mod tests {
    use super::applicable;
    use localixd_contracts::ids::HarnessId;
    use serde_json::json;

    fn options() -> serde_json::Value {
        json!([
            { "configId": "llm", "category": "model", "type": "select", "currentValue": "fast", "options": [{ "value": "fast", "name": "Fast" }, { "value": "deep", "name": "Deep" }] },
            { "configId": "plan", "type": "boolean", "currentValue": false },
        ])
    }

    #[test]
    fn the_picker_is_the_harnesss_model_and_what_it_does_not_offer_is_ignored() {
        let fake = HarnessId::try_from("fake".to_owned()).unwrap();
        let entry = |config: &str, kind: &str, value: serde_json::Value| json!({ "configId": config, "type": kind, "value": value });
        assert_eq!(
            applicable(&fake, &options(), &entry("model", "id", json!("fake/deep"))),
            Some((json!("llm"), "id", json!("deep")))
        );
        assert_eq!(
            applicable(
                &fake,
                &options(),
                &entry("model", "id", json!("other/deep"))
            ),
            None
        );
        assert_eq!(
            applicable(&fake, &options(), &entry("model", "id", json!("fake"))),
            None
        );
        assert_eq!(
            applicable(&fake, &options(), &entry("llm", "id", json!("slow"))),
            None
        );
        assert_eq!(
            applicable(&fake, &options(), &entry("plan", "id", json!(true))),
            None
        );
        assert_eq!(
            applicable(&fake, &options(), &entry("plan", "boolean", json!(true))),
            Some((json!("plan"), "boolean", json!(true)))
        );
        assert_eq!(
            applicable(&fake, &options(), &entry("nothing", "id", json!("x"))),
            None
        );
    }
}
