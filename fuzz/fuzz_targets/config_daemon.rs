//! `daemon.toml`, read and its link set, and the URL parser, as anyone could write it (V5): nothing
//! panics, and what reads writes back to text that reads the same. The property is
//! `localixd-config`'s, shared with its stable tests (`crates/config/tests/config/fuzzing.rs`, run
//! over this target's corpus by `seeds`).

#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../crates/config/tests/config/fuzzing.rs"]
#[allow(dead_code, reason = "each target runs one of the shared properties")]
mod fuzzing;

fuzz_target!(|data: &[u8]| fuzzing::daemon_toml(data));
