//! A call of ours as a client sends it: the method's name, a newline, and its params as JSON
//! (`Request::parse`, what the daemon does with every `_ai.localix/*` call). Whatever the bytes,
//! parsing never panics, and a call that parses writes back params that parse to the same call.

#![no_main]

use libfuzzer_sys::fuzz_target;
use localixd_contracts::ext::methods::Request;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let (method, params) = text.split_once('\n').unwrap_or((text, ""));
    let params = (!params.is_empty()).then_some(params);
    let Ok(call) = Request::parse(method, params) else {
        return;
    };
    let written = call.params_text().expect("a parsed call writes back");
    let again = Request::parse(method, Some(&written)).expect("written params parse again");
    assert_eq!(again, call, "a call reads back as itself");
});
