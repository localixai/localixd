//! The lines a harness's program writes when it is asked for its usage, heard by the core's
//! `Conversation` (`localixd_core::Conversation`): whatever it writes, hearing never panics, ends
//! within `ASK_LINES` lines, and an answer is only one to the last request.

#![no_main]

use libfuzzer_sys::fuzz_target;
use localixd_core::{ASK_LINES, AskCall, Conversation, Heard};

fn call(method: &str, notification: bool) -> AskCall {
    AskCall {
        method: method.to_owned(),
        params: None,
        notification,
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let calls = vec![call("initialize", false), call("initialized", true), call("read", false)];
    let (mut conversation, _first) = Conversation::begin(calls);
    let mut requests = 1;
    for (at, line) in text.lines().enumerate() {
        match conversation.heard(line) {
            Heard::Write(lines) => requests += lines.len() - 1,
            Heard::Wait => {}
            Heard::Answered(_) => {
                assert!(requests >= 2, "answered before the last request was written");
                return;
            }
            Heard::Failed(_) => return,
        }
        assert!(at < ASK_LINES, "heard more than the bound");
    }
});
