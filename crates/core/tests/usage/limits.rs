//! Reading a window from a harness's `_meta` by its `limits`, against a model (V1): any rules
//! (where the word sits, its fields' paths, use out of 1 or of 100, resets in seconds or
//! milliseconds or none, the window names) and any `_meta` (the word present, missing or not an
//! object; each field present, absent or of the wrong type; window names the rules do not know),
//! seeded so a failure repeats; and any JSON at all read without a panic.

use std::collections::BTreeMap;

use localixd_contracts::time::Timestamp;
use localixd_contracts::wire::Meta;
use localixd_core::usage::{Limits, Named, Resets, ResetsIn, UsedOf, WindowAt};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::{Map, Value, json};

const WALL: u64 = 1_764_288_000_000;
/// The first millisecond of the year 10000, which the wire cannot write.
const YEAR_10000: u64 = 253_402_300_800_000;
const NAMES: [&str; 4] = ["n1", "n2", "n3", "unknown"];

fn config(cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(20_261_128),
        failure_persistence: None,
        ..Config::default()
    }
}

#[derive(Debug, Clone)]
enum Name {
    Absent,
    Known(usize),
    Number,
}

#[derive(Debug, Clone)]
enum Used {
    Absent,
    Number(f64),
    Whole(i64),
    Text,
    Flag,
}

#[derive(Debug, Clone)]
enum Moment {
    Absent,
    Whole(u64),
    Fraction(f64),
    Negative(i64),
    Text,
}

#[derive(Debug, Clone, Copy)]
enum Place {
    Placed,
    NotAnObject,
    Missing,
}

#[derive(Debug, Clone)]
struct Case {
    limits: Limits,
    place: Place,
    name: Name,
    used: Used,
    moment: Moment,
}

fn keys(first: &'static str) -> impl Strategy<Value = Vec<String>> {
    proptest::option::of(Just("k")).prop_map(move |deeper| {
        std::iter::once(first)
            .chain(deeper)
            .map(str::to_owned)
            .collect()
    })
}

fn limits() -> impl Strategy<Value = Limits> {
    let at = proptest::collection::vec(prop_oneof![Just("a"), Just("vendor.example/x")], 0..3)
        .prop_map(|keys| keys.into_iter().map(str::to_owned).collect::<Vec<_>>());
    let used_of = prop_oneof![Just(UsedOf::One), Just(UsedOf::Hundred)];
    let unit = prop_oneof![Just(ResetsIn::Seconds), Just(ResetsIn::Milliseconds)];
    let resets = proptest::option::of((keys("r"), unit))
        .prop_map(|resets| resets.map(|(at, unit)| Resets { at, unit }));
    let windows = proptest::collection::btree_set(0..3_usize, 0..4).prop_map(|known| {
        known
            .into_iter()
            .map(|at| {
                let named = Named {
                    id: format!("w_{at}").try_into().unwrap(),
                    label: format!("Window {at}"),
                };
                (NAMES[at].to_owned(), named)
            })
            .collect::<BTreeMap<_, _>>()
    });
    (at, keys("w"), keys("u"), used_of, resets, windows).prop_map(
        |(at, window, used, used_of, resets, windows)| Limits {
            at,
            window: WindowAt::One(window),
            used,
            used_of,
            resets,
            windows,
            ask: None,
        },
    )
}

fn case() -> impl Strategy<Value = Case> {
    let place = prop_oneof![8 => Just(Place::Placed), 1 => Just(Place::NotAnObject), 1 => Just(Place::Missing)];
    let name = prop_oneof![1 => Just(Name::Absent), 6 => (0..4_usize).prop_map(Name::Known), 1 => Just(Name::Number)];
    let used = prop_oneof![
        1 => Just(Used::Absent),
        5 => (-1.0..200.0_f64).prop_map(Used::Number),
        2 => (-5..150_i64).prop_map(Used::Whole),
        1 => Just(Used::Text),
        1 => Just(Used::Flag),
    ];
    let moment = prop_oneof![
        1 => Just(Moment::Absent),
        5 => prop_oneof![0..400_000_000_000_000_u64, Just(u64::MAX)].prop_map(Moment::Whole),
        1 => (0.5..1e12_f64).prop_map(Moment::Fraction),
        1 => (i64::MIN..0).prop_map(Moment::Negative),
        1 => Just(Moment::Text),
    ];
    (limits(), place, name, used, moment).prop_map(|(limits, place, name, used, moment)| Case {
        limits,
        place,
        name,
        used,
        moment,
    })
}

/// `value` at `path` inside `object`, making the objects on the way.
fn put(object: &mut Map<String, Value>, path: &[String], value: Value) {
    let Some((last, before)) = path.split_last() else {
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
    at.insert(last.clone(), value);
}

/// Where a case's word names its window.
fn name_path(limits: &Limits) -> &[String] {
    match &limits.window {
        WindowAt::One(path) | WindowAt::Each(path) => path,
    }
}

/// The `_meta` the case describes, with a trace key beside it.
fn meta(case: &Case) -> Meta {
    let mut word = Map::new();
    let reset_path = case
        .limits
        .resets
        .as_ref()
        .map_or_else(|| vec!["r".to_owned()], |r| r.at.clone());
    match case.name {
        Name::Absent => {}
        Name::Known(at) => put(&mut word, name_path(&case.limits), json!(NAMES[at])),
        Name::Number => put(&mut word, name_path(&case.limits), json!(7)),
    }
    match case.used {
        Used::Absent => {}
        Used::Number(used) => put(&mut word, &case.limits.used, json!(used)),
        Used::Whole(used) => put(&mut word, &case.limits.used, json!(used)),
        Used::Text => put(&mut word, &case.limits.used, json!("42")),
        Used::Flag => put(&mut word, &case.limits.used, json!(true)),
    }
    match case.moment {
        Moment::Absent => {}
        Moment::Whole(at) => put(&mut word, &reset_path, json!(at)),
        Moment::Fraction(at) => put(&mut word, &reset_path, json!(at)),
        Moment::Negative(at) => put(&mut word, &reset_path, json!(at)),
        Moment::Text => put(&mut word, &reset_path, json!("soon")),
    }
    let mut meta = Map::new();
    meta.insert("traceparent".to_owned(), json!("00-t"));
    match (case.place, case.limits.at.is_empty()) {
        (Place::Placed, true) => meta.extend(word),
        (Place::Placed, false) => put(&mut meta, &case.limits.at, Value::Object(word)),
        (Place::NotAnObject, false) => put(&mut meta, &case.limits.at, json!("word")),
        (Place::NotAnObject | Place::Missing, _) => {}
    }
    meta
}

/// What the model says is read: the window's id and label, its use in percent, its reset (ms).
fn model(case: &Case) -> Option<(String, String, f64, Option<u64>)> {
    let placed = matches!(case.place, Place::Placed);
    let Name::Known(at) = case.name else {
        return None;
    };
    let named = case.limits.windows.get(NAMES[at]).filter(|_| placed)?;
    let said = match case.used {
        Used::Number(used) => used,
        Used::Whole(used) => i32::try_from(used).map(f64::from).ok()?,
        Used::Absent | Used::Text | Used::Flag => return None,
    };
    let scale = match case.limits.used_of {
        UsedOf::One => 100.0,
        UsedOf::Hundred => 1.0,
    };
    let percent = (said * scale).clamp(0.0, 100.0);
    let resets = match (&case.limits.resets, &case.moment) {
        (Some(resets), Moment::Whole(at)) => match resets.unit {
            ResetsIn::Seconds => at.checked_mul(1_000),
            ResetsIn::Milliseconds => Some(*at),
        }
        .filter(|ms| *ms < YEAR_10000),
        _ => None,
    };
    Some((named.id.to_string(), named.label.clone(), percent, resets))
}

proptest! {
    #![proptest_config(config(4096))]

    #[test]
    fn a_window_is_read_from_meta_as_the_model_says(case in case()) {
        let read = case.limits.read(&meta(&case), WALL).into_iter().map(|window| {
            (
                window.id.to_string(),
                window.label,
                window.used_percent.get(),
                window.resets_at.as_ref().and_then(Timestamp::unix_millis),
                window.seen_at.as_ref().and_then(Timestamp::unix_millis),
            )
        }).collect::<Vec<_>>();
        let expected: Vec<_> = model(&case)
            .map(|(id, label, used, resets)| (id, label, used, resets, Some(WALL)))
            .into_iter()
            .collect();
        prop_assert_eq!(read, expected, "meta: {}", Value::Object(meta(&case)));
    }
}

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| json!(n)),
        any::<u64>().prop_map(|n| json!(n)),
        (-1e20..1e20_f64).prop_map(|n| json!(n)),
        prop_oneof![Just("short"), Just("used"), Just("x")].prop_map(|s| json!(s)),
    ];
    leaf.prop_recursive(4, 48, 6, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            proptest::collection::btree_map(
                prop_oneof![
                    Just("a"),
                    Just("vendor.example/x"),
                    Just("w"),
                    Just("u"),
                    Just("r"),
                    Just("k")
                ],
                inner,
                0..5
            )
            .prop_map(|map| Value::Object(
                map.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
            )),
        ]
    })
}

proptest! {
    #![proptest_config(config(2048))]

    #[test]
    fn any_json_is_read_without_a_panic_and_only_as_a_window_the_rules_name(
        limits in limits(),
        meta in proptest::collection::btree_map(
            prop_oneof![Just("a"), Just("vendor.example/x"), Just("w"), Just("u")],
            json_value(),
            0..4,
        ),
    ) {
        let meta: Meta = meta.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        for window in limits.read(&meta, WALL) {
            prop_assert!(limits.windows.values().any(|named| named.id == window.id));
            prop_assert!((0.0..=100.0).contains(&window.used_percent.get()));
        }
    }
}
