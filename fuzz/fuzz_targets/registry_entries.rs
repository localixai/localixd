//! The ACP registry's JSON, its entries read and what each becomes, as anyone could write it (V5): nothing panics, and what
//! reads holds its property. The property is `localixd-registry`'s, shared with its stable tests
//! (`crates/registry/tests/support/fuzzing.rs`, run over this target's corpus by `props`).

#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../crates/registry/tests/support/fuzzing.rs"]
#[allow(dead_code, reason = "each target runs one of the shared properties")]
mod fuzzing;

fuzz_target!(|data: &[u8]| fuzzing::registry_entries(data));
