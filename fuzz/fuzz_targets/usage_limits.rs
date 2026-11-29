//! A harness's `_meta` read by `limits` (`localixd_core::usage::Limits::read`): whatever JSON a
//! harness sends, the reading never panics and reads only a window its rules name, used between
//! 0 and 100 percent.

#![no_main]

use std::collections::BTreeMap;

use libfuzzer_sys::fuzz_target;
use localixd_core::usage::{Limits, Named, Resets, ResetsIn, UsedOf};

fn limits(used_of: UsedOf, unit: ResetsIn) -> Limits {
    let named = Named {
        id: "five_hour".to_owned().try_into().unwrap(),
        label: "5-hour".to_owned(),
    };
    Limits {
        at: vec!["limit".to_owned()],
        window: vec!["kind".to_owned()],
        used: vec!["used".to_owned()],
        used_of,
        resets: Some(Resets {
            at: vec!["resets".to_owned()],
            unit,
        }),
        windows: BTreeMap::from([("short".to_owned(), named)]),
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(serde_json::Value::Object(meta)) = serde_json::from_slice(data) else {
        return;
    };
    for (used_of, unit) in [
        (UsedOf::One, ResetsIn::Seconds),
        (UsedOf::Hundred, ResetsIn::Milliseconds),
    ] {
        if let Some(window) = limits(used_of, unit).read(&meta, 1_764_288_000_000) {
            assert_eq!(window.id.as_str(), "five_hour");
            assert!((0.0..=100.0).contains(&window.used_percent.get()));
        }
    }
});
