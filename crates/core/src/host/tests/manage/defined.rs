//! A harness a client adds by its command: a change of its own that carries the command, answered
//! as an add with the check's list; a command the contract refuses is no call at all.

use localixd_contracts::ext::harnesses::HarnessStateKind;
use serde_json::json;

use super::super::{asked, entry, found, world};
use super::{call, caller, changes, id, made};
use crate::host::{Call, Host};
use crate::io::{HarnessChange, ReadAnswer};
use crate::route::{Family, Parsed};

#[test]
fn a_harness_added_by_its_command_is_defined_and_answered_as_an_add() {
    let mut world = world(vec![]);
    let mut host = Host::default();
    let command = json!({ "name": "Mine", "argv": ["/opt/mine", "acp"], "env": { "MODE": "acp" } });
    let params = json!({ "id": "mine", "force": true, "command": command });
    call(
        &mut host,
        &mut world,
        caller(1, 5),
        "_ai.localix/harnesses/add",
        params,
    );
    let (change, waiting) = changes(&mut world).remove(0);
    assert_eq!(
        change,
        HarnessChange::Define {
            id: id("mine"),
            command: serde_json::from_value(command).unwrap(),
            force: true,
        }
    );
    made(
        &mut host,
        &mut world,
        waiting,
        ReadAnswer::HarnessChanged(Ok(vec![])),
    );
    let (_, waiting) = asked(&mut world).remove(0);
    let mut mine = entry("mine", HarnessStateKind::Missing, "");
    mine.checked.removable = true;
    let told = found(&mut host, &mut world, waiting, vec![mine]);
    let answer = &told
        .iter()
        .find(|(_, method, _)| method == "answer 5")
        .unwrap()
        .2;
    assert_eq!(answer["changed"], json!(["mine"]));
    assert_eq!(answer["notes"], json!([]), "an add's result, notes and all");
    assert_eq!(answer["harnesses"][0]["removable"], true);
}

#[test]
fn a_command_the_contract_refuses_is_not_a_call() {
    for command in [
        json!({ "name": "", "argv": ["mine"] }),
        json!({ "name": "Mine", "argv": [] }),
        json!({ "name": "Mine", "argv": ["bin/mine"] }),
        json!({ "name": "Mine", "argv": ["mine"], "env": { "lower": "x" } }),
    ] {
        let params = json!({ "id": "mine", "command": command });
        let parsed = Call::parse("_ai.localix/harnesses/add", params);
        assert!(matches!(parsed, Parsed::Mine(Err(_))), "{command}");
    }
}
