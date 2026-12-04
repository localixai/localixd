//! What a harness says of its windows is kept in its facts (`HarnessFacts::usage`) whenever a use
//! or a reset moves, and a core started with those facts lists them at once, as old as they are
//! and `stale` past a reset; a harness without `limits` now gets none of what was kept.

use std::collections::BTreeMap;

use localixd_contracts::ext::usage::UsageWindow;
use localixd_contracts::store::{HarnessFacts, KeptUsage};
use localixd_contracts::time::Timestamp;
use serde_json::{Value, json};

use crate::asked;
use crate::rig::{Rig, WALL_MS, id, limits, word};

fn alpha(rig: &mut Rig, me: localixd_core::ConnId) -> Value {
    rig.call(me, "_ai.localix/usage/list", json!({}))["usage"][0].clone()
}

#[test]
fn a_word_that_moves_a_window_is_kept_and_one_that_does_not_is_not() {
    let mut rig = Rig::new();
    let me = rig.owner();
    let session = rig.new_session(me);
    let resets = WALL_MS / 1_000 + 600;
    rig.turn(me, &session, Some(word("short", 0.4, Some(resets))), None);
    rig.turn(me, &session, Some(word("short", 0.4, Some(resets))), None);
    let kept: Vec<_> = rig
        .kept
        .iter()
        .filter_map(|(h, f)| f.usage.clone().map(|u| (h.clone(), u)))
        .collect();
    assert_eq!(kept.len(), 1, "kept once: {kept:?}");
    let (harness, usage) = &kept[0];
    assert_eq!(harness.as_str(), "alpha");
    assert_eq!(usage.windows[0].id.as_str(), "five_hour");
    assert_eq!(usage.said_at_ms, WALL_MS + rig.now);
}

#[test]
fn an_answer_from_the_program_is_kept() {
    let mut rig = asked::rig();
    let me = rig.owner();
    rig.call(me, "_ai.localix/usage/list", json!({}));
    let (ask, _) = rig.asks.remove(0);
    rig.answer_ask(ask, Ok(asked::answer(7)));
    let usage = rig
        .kept
        .iter()
        .find_map(|(_, facts)| facts.usage.clone())
        .unwrap();
    assert_eq!(usage.windows.len(), 1);
}

fn kept(
    resets_after_s: u64,
    said_ms_ago: u64,
) -> BTreeMap<localixd_contracts::ids::HarnessId, HarnessFacts> {
    let window: UsageWindow = serde_json::from_value(json!({
        "id": "weekly", "label": "Weekly", "usedPercent": 69.0,
        "resetsAt": Timestamp::from_unix_millis(WALL_MS + resets_after_s * 1_000).unwrap(),
    }))
    .unwrap();
    let usage = KeptUsage {
        windows: vec![window],
        said_at_ms: WALL_MS - said_ms_ago,
    };
    let facts = HarnessFacts {
        usage: Some(usage),
        ..HarnessFacts::default()
    };
    BTreeMap::from([(id("alpha"), facts.clone()), (id("beta"), facts)])
}

#[test]
fn a_restart_lists_the_kept_windows_at_once_with_their_age() {
    let limits = BTreeMap::from([(id("alpha"), limits())]);
    let mut rig = Rig::booted(limits, kept(3_600, 90_000), BTreeMap::new());
    let me = rig.owner();
    let listed = alpha(&mut rig, me);
    assert_eq!(listed["windows"][0]["id"], json!("weekly"));
    assert_eq!(listed["ageMs"], json!(90_000));
    assert_eq!(listed["stale"], json!(false));
    let beta = rig.call(me, "_ai.localix/usage/list", json!({}))["usage"][1].clone();
    assert_eq!(
        beta["windows"],
        json!([]),
        "beta has no limits: nothing of it is shown"
    );
    rig.advance(3_600_000);
    assert_eq!(alpha(&mut rig, me)["stale"], json!(true));
}

#[test]
fn a_kept_figure_that_is_fresh_asks_nothing_and_an_old_one_asks() {
    let limits = BTreeMap::from([(id("alpha"), asked::asked_limits())]);
    let mut rig = Rig::booted(limits.clone(), kept(3_600, 1_000), BTreeMap::new());
    let me = rig.owner();
    alpha(&mut rig, me);
    assert_eq!(rig.asks.len(), 0, "a minute-old figure is fresh");
    let mut rig = Rig::booted(
        limits,
        kept(3_600, localixd_core::usage::FRESH_MS),
        BTreeMap::new(),
    );
    let me = rig.owner();
    alpha(&mut rig, me);
    assert_eq!(rig.asks.len(), 1, "an old one asks");
}
