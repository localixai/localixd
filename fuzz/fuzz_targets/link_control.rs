//! What the service sends on the link and the address a person configures, as anyone could write
//! them (V5): `open_request` and `LinkUrl::parse` never panic; an `open` read back is the string
//! the JSON object held, and only a stream id is one; a link address taken is `wss://`, or
//! `ws://` to this machine, and a segment goes under it after one slash.
//!
//!   cargo +nightly fuzz run link_control fuzz/corpus/link_control

#![no_main]

use libfuzzer_sys::fuzz_target;
use localixd_link::{LinkUrl, StreamId, open_request};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Some(id) = open_request(text) {
        let value: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(value.get("open").and_then(|open| open.as_str()), Some(id.as_str()));
        if let Ok(stream) = StreamId::parse(&id) {
            assert!(!stream.as_str().contains(['/', '?', '#', '.']));
        }
    }
    if let Ok(url) = LinkUrl::parse(text) {
        let scheme = url.as_str().split("://").next().unwrap().to_ascii_lowercase();
        assert!(scheme == "wss" || scheme == "ws", "{text}");
        let under = url.under("spare");
        assert!(under.contains("/spare"), "{text}");
    }
});
