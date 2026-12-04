//! A word that holds many windows keyed by name (`each`), against a model (V1): any rules (where
//! the word sits, where the windows' object is in it or the word itself, use out of 1 or of 100,
//! resets or none, the window names) and any word (windows named or not, each one's word an
//! object or not, its use a number or not), seeded so a failure repeats. Every window the rules
//! name whose use is a number is read, in the order the object holds them, and no other.

use std::collections::BTreeMap;

use localixd_contracts::time::Timestamp;
use localixd_contracts::wire::Meta;
use localixd_core::usage::{Limits, Named, Resets, ResetsIn, UsedOf, WindowAt};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::{Map, Value, json};

const WALL: u64 = 1_764_288_000_000;
const NAMES: [&str; 4] = ["five_hour", "seven_day", "credits", "unknown"];

fn config(cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(20_261_204),
        failure_persistence: None,
        ..Config::default()
    }
}

/// One window's word in the object.
#[derive(Debug, Clone)]
enum Said {
    /// Its use (and its reset in seconds, if any).
    Used(f64, Option<u64>),
    /// Its use is text.
    Text,
    /// Its word is not an object.
    NotAnObject,
}

fn path(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn limits() -> impl Strategy<Value = Limits> {
    let at = prop_oneof![Just(path(&[])), Just(path(&["_claude/rateLimit"]))];
    let each = prop_oneof![
        Just(path(&[])),
        Just(path(&["windows"])),
        Just(path(&["a", "b"]))
    ];
    let used_of = prop_oneof![Just(UsedOf::One), Just(UsedOf::Hundred)];
    let resets = any::<bool>();
    let known = proptest::collection::btree_set(0..3_usize, 0..4);
    (at, each, used_of, resets, known).prop_map(|(at, each, used_of, resets, known)| Limits {
        at,
        window: WindowAt::Each(each),
        used: path(&["utilization"]),
        used_of,
        resets: resets.then(|| Resets {
            at: path(&["resetsAt"]),
            unit: ResetsIn::Seconds,
        }),
        windows: known
            .into_iter()
            .map(|at| {
                let named = Named {
                    id: format!("w_{at}").try_into().unwrap(),
                    label: format!("Window {at}"),
                };
                (NAMES[at].to_owned(), named)
            })
            .collect(),
        ask: None,
    })
}

fn said() -> impl Strategy<Value = Said> {
    prop_oneof![
        6 => (-0.5..1.5_f64, proptest::option::of(0..4_000_000_000_u64))
            .prop_map(|(used, at)| Said::Used(used, at)),
        1 => Just(Said::Text),
        1 => Just(Said::NotAnObject),
    ]
}

/// `value` at `path` inside `object` (the object itself for an empty path).
fn put(object: &mut Map<String, Value>, path: &[String], value: Map<String, Value>) {
    let Some((last, before)) = path.split_last() else {
        object.extend(value);
        return;
    };
    let mut at = object;
    for key in before {
        at = at
            .entry(key.clone())
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .unwrap();
    }
    at.insert(last.clone(), Value::Object(value));
}

fn meta(limits: &Limits, said: &BTreeMap<usize, Said>) -> Meta {
    let mut windows = Map::new();
    for (at, said) in said {
        let word = match said {
            Said::Used(used, None) => json!({ "utilization": used }),
            Said::Used(used, Some(at)) => json!({ "utilization": used, "resetsAt": at }),
            Said::Text => json!({ "utilization": "42" }),
            Said::NotAnObject => json!(7),
        };
        windows.insert(NAMES[*at].to_owned(), word);
    }
    let WindowAt::Each(each) = &limits.window else {
        panic!("an each form");
    };
    let mut word = Map::new();
    word.insert("status".to_owned(), json!("allowed"));
    put(&mut word, each, windows);
    let mut meta = Map::new();
    meta.insert("traceparent".to_owned(), json!("00-t"));
    put(&mut meta, &limits.at, word);
    meta
}

/// The model: each named window with a numeric use, in name order.
fn model(limits: &Limits, said: &BTreeMap<usize, Said>) -> Vec<(String, f64, Option<u64>)> {
    said.iter()
        .filter_map(|(at, said)| {
            let named = limits.windows.get(NAMES[*at])?;
            let Said::Used(used, moment) = said else {
                return None;
            };
            let scale = if limits.used_of == UsedOf::One {
                100.0
            } else {
                1.0
            };
            let resets = moment
                .filter(|_| limits.resets.is_some())
                .map(|s| s * 1_000);
            Some((
                named.id.to_string(),
                (used * scale).clamp(0.0, 100.0),
                resets,
            ))
        })
        .collect()
}

proptest! {
    #![proptest_config(config(2048))]

    #[test]
    fn every_named_window_of_the_object_is_read_as_the_model_says(
        limits in limits(),
        said in proptest::collection::btree_map(0..4_usize, said(), 0..4),
    ) {
        let meta = meta(&limits, &said);
        let read: Vec<_> = limits
            .read(&meta, WALL)
            .into_iter()
            .map(|window| {
                (
                    window.id.to_string(),
                    window.used_percent.get(),
                    window.resets_at.as_ref().and_then(Timestamp::unix_millis),
                )
            })
            .collect();
        prop_assert_eq!(read, model(&limits, &said), "meta: {}", Value::Object(meta));
    }
}

#[test]
fn the_word_of_the_agent_this_form_was_made_for_reads_its_one_weekly_window() {
    // A word as an agent sends it: the window it names at the top, its percent only in the map.
    let limits = Limits {
        at: path(&["_claude/rateLimit"]),
        window: WindowAt::Each(path(&["unifiedWindows"])),
        used: path(&["utilization"]),
        used_of: UsedOf::One,
        resets: Some(Resets {
            at: path(&["resetsAt"]),
            unit: ResetsIn::Seconds,
        }),
        windows: BTreeMap::from([
            (
                "five_hour".to_owned(),
                Named {
                    id: "five_hour".to_owned().try_into().unwrap(),
                    label: "5-hour".to_owned(),
                },
            ),
            (
                "seven_day".to_owned(),
                Named {
                    id: "weekly".to_owned().try_into().unwrap(),
                    label: "Weekly".to_owned(),
                },
            ),
        ]),
        ask: None,
    };
    let meta: Meta = serde_json::from_value(json!({ "_claude/rateLimit": {
        "status": "allowed", "resetsAt": 1_796_670_000, "rateLimitType": "seven_day",
        "overageStatus": "rejected", "overageDisabledReason": "org_level_disabled",
        "isUsingOverage": false,
        "unifiedWindows": { "seven_day": {
            "utilization": 0.69, "resetsAt": 1_796_670_000, "status": "allowed" } } } }))
    .unwrap();
    let read = limits.read(&meta, WALL);
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].id.as_str(), "weekly");
    assert!((read[0].used_percent.get() - 69.0).abs() < 1e-9);
    assert_eq!(
        read[0].resets_at.as_ref().and_then(Timestamp::unix_millis),
        Some(1_796_670_000_000)
    );
}
