//! The harnesses' usage as a client sees it: `alpha` says its windows in the `_meta` of what it
//! sends (`rig::limits`), `beta` has no `limits`.

use localixd_contracts::access::{Capability, Decision, Decisions, DeviceGrant};
use localixd_contracts::ids::DeviceId;
use serde_json::{Value, json};

use crate::rig::{KEY, Rig, id, word};

/// An entry without the moments it was sent at.
fn shape(entry: &Value) -> Value {
    let mut entry = entry.clone();
    let object = entry.as_object_mut().unwrap();
    assert!(object.remove("checkedAt").unwrap().is_string());
    assert!(object.remove("ageMs").unwrap().is_u64());
    if let Some(windows) = object.get_mut("windows").and_then(Value::as_array_mut) {
        for window in windows {
            assert!(window.as_object_mut().unwrap().remove("seenAt").is_some());
        }
    }
    entry
}

fn listed(rig: &mut Rig, conn: localixd_core::ConnId, method: &str) -> Vec<Value> {
    let answer = rig.call(conn, method, json!({}));
    answer["usage"]
        .as_array()
        .unwrap()
        .iter()
        .map(shape)
        .collect()
}

#[test]
fn before_alpha_says_anything_it_is_ok_with_no_window_and_beta_is_not_supported() {
    let mut rig = Rig::new();
    let me = rig.owner();
    let expected = [
        json!({ "harness": "alpha", "state": "ok", "windows": [], "stale": false }),
        json!({ "harness": "beta", "state": "unavailable", "reason": "not-supported",
            "windows": [], "stale": false }),
    ];
    assert_eq!(listed(&mut rig, me, "_ai.localix/usage/list"), expected);
    assert_eq!(
        listed(&mut rig, me, "_ai.localix/usage/refresh"),
        expected,
        "refresh reads nothing: it answers what the board holds"
    );
}

#[test]
fn a_word_in_an_updates_meta_moves_the_board_and_is_told_but_never_crosses_to_a_client() {
    let mut rig = Rig::new();
    let me = rig.owner();
    rig.call(me, "_ai.localix/usage/watch", json!({}));
    let session = rig.new_session(me);
    rig.turn(me, &session, Some(word("short", 0.25, None)), None);
    let told: Vec<Value> = rig.told(me).iter().map(shape).collect();
    let five = json!({ "id": "five_hour", "label": "5-hour", "usedPercent": 25.0 });
    assert_eq!(
        told,
        [json!({ "harness": "alpha", "state": "ok", "windows": [five], "stale": false })]
    );
    let updates = rig.notes(me, "session/update");
    assert!(!updates.is_empty(), "the client watches its session");
    for update in updates {
        let meta = &update["update"]["_meta"];
        assert!(
            meta.get(KEY).is_none(),
            "the harness's key crossed (D4): {update}"
        );
    }
}

#[test]
fn a_word_in_an_answers_meta_moves_the_board_and_beta_saying_one_moves_nothing() {
    let mut rig = Rig::new();
    let me = rig.owner();
    let session = rig.new_session(me);
    rig.turn(
        me,
        &session,
        None,
        Some(word("long", 0.5, Some(1_764_892_800))),
    );
    let entries = listed(&mut rig, me, "_ai.localix/usage/list");
    let weekly = json!({ "id": "weekly", "label": "Weekly", "usedPercent": 50.0,
        "resetsAt": "2025-12-05T00:00:00.000Z" });
    assert_eq!(entries[0]["windows"], json!([weekly]));
    assert_eq!(entries[1]["windows"], json!([]), "beta has no limits");
}

/// A device with `usage.read` (or not) and these harnesses.
fn device(usage: bool, harnesses: Option<Vec<&str>>) -> DeviceGrant {
    let decision = if usage {
        Decision::Allow
    } else {
        Decision::Deny
    };
    DeviceGrant {
        device: DeviceId::try_from("phone".to_owned()).unwrap(),
        name: "phone".to_owned(),
        decisions: Decisions::all(Decision::Deny).with(Capability::UsageRead, decision),
        folders: None,
        harnesses: harnesses.map(|list| list.into_iter().map(id).collect()),
    }
}

#[test]
fn only_the_devices_harnesses_and_a_device_without_usage_read_is_refused() {
    let mut rig = Rig::new();
    let narrowed = rig.client(device(true, Some(vec!["beta"])));
    rig.call(narrowed, "_ai.localix/usage/watch", json!({}));
    let seen = listed(&mut rig, narrowed, "_ai.localix/usage/list");
    let harnesses: Vec<&Value> = seen.iter().map(|entry| &entry["harness"]).collect();
    assert_eq!(harnesses, [&json!("beta")]);
    let me = rig.owner();
    let session = rig.new_session(me);
    rig.turn(me, &session, Some(word("short", 0.9, None)), None);
    assert!(
        rig.told(narrowed).is_empty(),
        "alpha, which it may not see, is not told it"
    );
    let phone = rig.client(device(false, None));
    let req = rig.request(phone, "_ai.localix/usage/list", json!({}));
    assert_eq!(rig.answer(phone, req), Some(Err(-32003)));
}
