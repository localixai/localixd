//! MCP servers' addresses and `_meta` as a client or a harness could give them (V5): any text as
//! an MCP server's URL, any JSON as a message crossing the daemon. Nothing panics; whether a URL
//! reaches this machine does not change with its case; a value cut once is cut for good, and every
//! `_meta` left holds trace keys alone (D4, S1).

#![no_main]

use libfuzzer_sys::fuzz_target;
use localixd_core::access::boundary::{crossed, crosses};
use localixd_core::access::reaches_this_machine;
use serde_json::Value;

fn trace_keys_alone(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().all(trace_keys_alone),
        Value::Object(object) => object.iter().all(|(key, item)| {
            if key == "_meta" {
                item.as_object()
                    .is_some_and(|meta| !meta.is_empty() && meta.keys().all(|key| crosses(key)))
                    && trace_keys_alone(item)
            } else {
                trace_keys_alone(item)
            }
        }),
        _ => true,
    }
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    assert_eq!(
        reaches_this_machine(&text),
        reaches_this_machine(&text.to_ascii_lowercase()),
        "{text:?} reads differently by case"
    );
    if let Ok(value) = serde_json::from_slice::<Value>(data) {
        let once = crossed(value);
        assert!(trace_keys_alone(&once));
        assert_eq!(crossed(once.clone()), once);
    }
});
