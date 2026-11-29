//! A select takes the values it offers now (ACP session config options): one it does not offer
//! is refused `-32602` by the daemon, the harness never asked, with the values offered in the
//! error's data, for the harness's own selects and the daemon's picker alike.

use crate::rig::{CWD, Rig};
use crate::{models, pick, prompt};
use serde_json::json;

fn mode() -> serde_json::Value {
    json!({ "configId": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": "ask", "options": [{ "value": "ask", "name": "Ask" }, { "value": "code", "name": "Code" }] })
}

#[test]
fn a_value_a_select_does_not_offer_is_refused_with_the_values_it_offers() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    let me = rig.client();
    let req = rig.request(me, "session/new", json!({ "cwd": CWD, "mcpServers": [] }));
    let asked = rig.take("session/new");
    let options = json!([models("fast", &["fast"]), mode()]);
    rig.answer(
        &asked,
        json!({ "sessionId": "a-1", "configOptions": options }),
    );
    assert!(Rig::answer_to(&rig.drain(me), req).is_ok());
    let set = |value: &str| json!({ "sessionId": "s-1", "configId": "mode", "type": "id", "value": value });
    let req = rig.request(me, "session/set_config_option", set("read-only"));
    assert_eq!(Rig::answer_to(&rig.drain(me), req), Err(-32602));
    assert_eq!(rig.refusals[&req]["values"], json!(["ask", "code"]));
    assert!(!rig.was_asked("session/set_config_option"));
    let req = rig.request(me, "session/set_config_option", set("code"));
    let asked = rig.take("session/set_config_option");
    assert_eq!(asked.params["value"], "code");
    let mut code = mode();
    code["currentValue"] = "code".into();
    rig.answer(
        &asked,
        json!({ "configOptions": [models("fast", &["fast"]), code] }),
    );
    assert!(Rig::answer_to(&rig.drain(me), req).is_ok());
    // After a turn the picker offers its harness alone, and says so when refusing another.
    prompt(&mut rig, me);
    rig.drain(me);
    let req = pick(&mut rig, me, "beta");
    assert_eq!(Rig::answer_to(&rig.drain(me), req), Err(-32602));
    assert_eq!(rig.refusals[&req]["values"], json!(["alpha/fast"]));
}
