//! A harness whose `limits` ask its own program (S8): asked on a client's `refresh`, and on its
//! `list` or `watch` only when the figure is missing, past a reset or older than `FRESH_MS`; one
//! ask at a time; the call answered at once and the watchers told when the answer comes; an ask
//! that fails leaves the board as it was (E5: nothing asked on a period).

use std::collections::BTreeMap;

use localixd_core::AskFailure;
use localixd_core::usage::{
    Ask, AskCall, FRESH_MS, Limits, Named, Resets, ResetsIn, UsedOf, WindowAt,
};
use serde_json::{Value, json};

use crate::rig::{Rig, WALL_MS, id};

fn path(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

/// `alpha`'s rules: its program's answer holds `{ limits: { primary: {...}, secondary: {...} } }`.
pub(crate) fn asked_limits() -> Limits {
    let named = |id: &str, label: &str| Named {
        id: id.to_owned().try_into().unwrap(),
        label: label.to_owned(),
    };
    let call = |method: &str, notification: bool| AskCall {
        method: method.to_owned(),
        params: None,
        notification,
    };
    Limits {
        at: Vec::new(),
        window: WindowAt::Each(path(&["limits"])),
        used: path(&["usedPercent"]),
        used_of: UsedOf::Hundred,
        resets: Some(Resets {
            at: path(&["resetsAt"]),
            unit: ResetsIn::Seconds,
        }),
        windows: BTreeMap::from([
            ("primary".to_owned(), named("five_hour", "5-hour")),
            ("secondary".to_owned(), named("weekly", "Weekly")),
        ]),
        ask: Some(Ask {
            argv: vec!["agent".to_owned(), "serve".to_owned()],
            env: BTreeMap::from([("HOME".to_owned(), "/home/me".to_owned())]),
            calls: vec![call("initialize", false), call("limits/read", false)],
        }),
    }
}

pub(crate) fn rig() -> Rig {
    let limits = BTreeMap::from([(id("alpha"), asked_limits())]);
    Rig::booted(limits, BTreeMap::new(), BTreeMap::new())
}

/// The program's answer: the 5-hour window at `used` percent, resetting in an hour.
pub(crate) fn answer(used: u64) -> Value {
    let resets = WALL_MS / 1_000 + 3_600;
    json!({ "limits": {
        "limitId": "x",
        "primary": { "usedPercent": used, "resetsAt": resets },
        "credits": { "balance": "0" },
    } })
}

fn alpha(rig: &mut Rig, me: localixd_core::ConnId, method: &str) -> Value {
    rig.call(me, method, json!({}))["usage"][0].clone()
}

#[test]
fn a_list_asks_once_answers_at_once_and_the_watchers_hear_the_answer() {
    let mut rig = rig();
    let me = rig.owner();
    rig.call(me, "_ai.localix/usage/watch", json!({}));
    assert_eq!(rig.asks.len(), 1, "no figure yet: the watch asks");
    let (ask, asked) = rig.asks.remove(0);
    assert_eq!(asked.argv, ["agent", "serve"]);
    assert_eq!(
        alpha(&mut rig, me, "_ai.localix/usage/list")["windows"],
        json!([])
    );
    assert_eq!(rig.asks.len(), 0, "one ask at a time");
    rig.answer_ask(ask, Ok(answer(42)));
    let told = rig.told(me);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0]["windows"][0]["id"], json!("five_hour"));
    assert_eq!(told[0]["windows"][0]["usedPercent"], json!(42.0));
    assert_eq!(
        told[0]["windows"].as_array().unwrap().len(),
        1,
        "credits are no window"
    );
    let listed = alpha(&mut rig, me, "_ai.localix/usage/list");
    assert_eq!(listed["windows"][0]["usedPercent"], json!(42.0));
    assert_eq!(rig.asks.len(), 0, "a fresh figure asks nothing");
    rig.advance(FRESH_MS);
    alpha(&mut rig, me, "_ai.localix/usage/list");
    assert_eq!(rig.asks.len(), 1, "an old figure asks again");
}

#[test]
fn a_refresh_always_asks_unless_an_ask_is_out() {
    let mut rig = rig();
    let me = rig.owner();
    alpha(&mut rig, me, "_ai.localix/usage/refresh");
    alpha(&mut rig, me, "_ai.localix/usage/refresh");
    assert_eq!(rig.asks.len(), 1);
    let (ask, _) = rig.asks.remove(0);
    rig.answer_ask(ask, Ok(answer(10)));
    alpha(&mut rig, me, "_ai.localix/usage/refresh");
    assert_eq!(rig.asks.len(), 1, "a refresh asks a fresh figure again");
}

#[test]
fn a_failed_ask_leaves_the_board_and_is_not_repeated_by_a_list_at_once() {
    let mut rig = rig();
    let me = rig.owner();
    alpha(&mut rig, me, "_ai.localix/usage/list");
    let (ask, _) = rig.asks.remove(0);
    rig.answer_ask(ask, Err(AskFailure::Late));
    let failed = rig.logs.iter().any(|log| log.event == "usage.ask_failed");
    assert!(failed, "the failure is logged: {:?}", rig.logs);
    let listed = alpha(&mut rig, me, "_ai.localix/usage/list");
    assert_eq!(listed["windows"], json!([]));
    assert_eq!(listed["state"], json!("ok"));
    assert_eq!(rig.asks.len(), 0, "asked a moment ago");
    rig.advance(FRESH_MS);
    alpha(&mut rig, me, "_ai.localix/usage/list");
    assert_eq!(rig.asks.len(), 1);
}

#[test]
fn an_asked_harness_reads_nothing_from_its_stream() {
    let mut rig = rig();
    let me = rig.owner();
    let session = rig.new_session(me);
    let meta = json!({ "limits": { "primary": { "usedPercent": 99 } } });
    rig.turn(me, &session, Some(meta), None);
    let listed = alpha(&mut rig, me, "_ai.localix/usage/list");
    assert_eq!(listed["windows"], json!([]));
}
