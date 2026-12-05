//! `files/write`'s two contents against the schema (`tests/fixtures/ai.localix.schema.json`):
//! a text is `data` exactly when the schema's pattern takes it and Rust's base64 reads it
//! (seeded, V1), and params with both contents or neither are refused by both, which the walk of
//! `tests/schema.rs` does not reach (it changes one field at a time).

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

use flowschema::Schema;
use localixd_contracts::ext::files::{FilesWriteParams, WriteContent};
use localixd_contracts::wire::Base64;
use localixd_contracts::wire::base64::{BASE64_CHARS, encode};
use proptest::prelude::*;
use serde_json::{Value, json};

fn doc() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ai.localix.schema.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn data_schema() -> Schema {
    Schema::new(&doc()["$defs"]["FilesWriteParams"]["properties"]["data"])
}

fn params_schema() -> Schema {
    let doc = doc();
    Schema::new(&json!({ "$defs": doc["$defs"], "$ref": "#/$defs/FilesWriteParams" }))
}

/// Characters a text is made of: the alphabet's edges, the padding, and some base64 never holds.
const SOUP: &[u8] = b"AQgwBEIMcgk048Zz9+/=-_. \n";

#[test]
fn params_with_both_contents_or_neither_are_refused_by_both() {
    let schema = params_schema();
    let base = json!({ "root": "/code", "path": "a.bin", "base": null });
    let with = |content: Value| {
        let mut params = base.clone();
        params
            .as_object_mut()
            .unwrap()
            .extend(content.as_object().unwrap().clone());
        params
    };
    for (content, taken) in [
        (json!({ "text": "hi" }), true),
        (json!({ "data": "aGk=" }), true),
        (json!({ "data": "" }), true),
        (json!({}), false),
        (json!({ "text": "hi", "data": "aGk=" }), false),
        (json!({ "data": "aGk" }), false),
        (json!({ "data": null }), false),
        (json!({ "text": null, "data": "aGk=" }), false),
    ] {
        let params = with(content);
        let rust = serde_json::from_value::<FilesWriteParams>(params.clone());
        assert_eq!(schema.matches(&params), taken, "the schema, {params}");
        assert_eq!(rust.is_ok(), taken, "Rust, {params}: {rust:?}");
    }
    let read: FilesWriteParams = serde_json::from_value(with(json!({ "data": "aGk=" }))).unwrap();
    assert_eq!(
        read.content,
        WriteContent::Data(Base64::new(b"hi".to_vec()))
    );
    assert_eq!(serde_json::to_value(&read).unwrap()["data"], "aGk=");
}

#[test]
fn the_longest_data_is_the_bound_and_one_group_more_is_refused_by_both() {
    let schema = data_schema();
    let longest = json!("A".repeat(BASE64_CHARS));
    let over = json!("A".repeat(BASE64_CHARS + 4));
    assert!(schema.matches(&longest));
    assert!(serde_json::from_value::<Base64>(longest).is_ok());
    assert!(!schema.matches(&over));
    assert!(serde_json::from_value::<Base64>(over).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(0xda7a_5c4e),
        ..ProptestConfig::default()
    })]

    /// Any text of the soup: the schema's `data` takes it exactly when Rust reads it.
    #[test]
    fn a_text_is_data_for_the_schema_exactly_when_rust_reads_it(
        text in proptest::collection::vec(proptest::sample::select(SOUP), 0..=12)
    ) {
        let text: String = text.into_iter().map(char::from).collect();
        let by_rust = serde_json::from_value::<Base64>(json!(text)).is_ok();
        prop_assert_eq!(data_schema().matches(&json!(text)), by_rust, "{:?}", text);
    }

    /// Written bytes with one character changed: the same agreement, near the valid ones.
    #[test]
    fn a_written_text_one_change_away_is_judged_alike(
        bytes in proptest::collection::vec(any::<u8>(), 1..16),
        at in any::<prop::sample::Index>(),
        with in proptest::sample::select(SOUP),
    ) {
        let mut text = encode(&bytes).into_bytes();
        let at = at.index(text.len());
        text[at] = with;
        let text = String::from_utf8(text).unwrap();
        let by_rust = serde_json::from_value::<Base64>(json!(text)).is_ok();
        prop_assert_eq!(data_schema().matches(&json!(text)), by_rust, "{:?}", text);
    }
}
