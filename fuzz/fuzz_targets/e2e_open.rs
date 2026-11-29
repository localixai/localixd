//! A stream's first frame, sealed frames and the wire after a real handshake, as a peer or the
//! relay could send them (V5): nothing panics or grows past its bound, only exactly what the peer
//! sent opens, anything else is refused with its typed error, and a refusal ends the channel. The
//! property is `localixd-e2e`'s, shared with its stable tests (`crates/e2e/tests/support/fuzzing.rs`,
//! run over this target's corpus by `tests/fuzzing.rs`). Run with a bound on one allocation:
//!
//!   cargo +nightly fuzz run e2e_open fuzz/corpus/e2e_open -- -malloc_limit_mb=64

#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../crates/e2e/tests/support/fuzzing.rs"]
#[allow(
    dead_code,
    reason = "the target runs the property; the stable tests use the rest"
)]
mod fuzzing;

fuzz_target!(|data: &[u8]| {
    fuzzing::open(data);
});
