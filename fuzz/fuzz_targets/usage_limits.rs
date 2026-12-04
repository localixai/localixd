//! A harness's `_meta` read by `limits` (`localixd_core::usage::Limits::read`), in both forms (one
//! window named at a path, or many keyed by name): whatever JSON a harness sends, the reading
//! never panics and reads only windows its rules name, each used between 0 and 100 percent.

#![no_main]

use std::collections::BTreeMap;

use libfuzzer_sys::fuzz_target;
use localixd_core::usage::{Limits, Named, Resets, ResetsIn, UsedOf, WindowAt};

fn limits(window: WindowAt, used_of: UsedOf, unit: ResetsIn) -> Limits {
    let named = Named {
        id: "five_hour".to_owned().try_into().unwrap(),
        label: "5-hour".to_owned(),
    };
    Limits {
        at: vec!["limit".to_owned()],
        window,
        used: vec!["used".to_owned()],
        used_of,
        resets: Some(Resets {
            at: vec!["resets".to_owned()],
            unit,
        }),
        windows: BTreeMap::from([("short".to_owned(), named)]),
        ask: None,
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(serde_json::Value::Object(meta)) = serde_json::from_slice(data) else {
        return;
    };
    for (window, used_of, unit) in [
        (WindowAt::One(vec!["kind".to_owned()]), UsedOf::One, ResetsIn::Seconds),
        (WindowAt::Each(vec!["windows".to_owned()]), UsedOf::Hundred, ResetsIn::Milliseconds),
        (WindowAt::Each(Vec::new()), UsedOf::One, ResetsIn::Seconds),
    ] {
        for window in limits(window, used_of, unit).read(&meta, 1_764_288_000_000) {
            assert_eq!(window.id.as_str(), "five_hour");
            assert!((0.0..=100.0).contains(&window.used_percent.get()));
        }
    }
});
