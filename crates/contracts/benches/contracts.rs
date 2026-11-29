//! The contract's hot calls with budgets (V7, "a line parsed"): every call of ours a client
//! sends is parsed by [`Request::parse`], and every update the daemon sends carries a cursor
//! and a place. `cargo bench -p localixd-contracts` fails when a median is over its budget.
//!
//! The budgets: a phone on the link sends at most a few calls a frame (16 ms), and a session's
//! replay sends up to 1000 turns of updates in one tail, each with a cursor to write; so a call's
//! params get 20 µs (800 in a frame) and a cursor 1 µs (16000 in a frame). Measured on the
//! owner's Mac (2026-11-28, criterion medians): files/search 203 ns, sessions/since 69 ns, a
//! cursor written 44 ns and read 37 ns.

use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_contracts::ext::methods::Request;
use localixd_contracts::stream::Cursor;

const CALL: Duration = Duration::from_micros(20);
const CURSOR: Duration = Duration::from_micros(1);

/// A `files/search` call as the web sends it, and a `sessions/since` one.
const SEARCH: &str = r#"{"root":"/Users/person/code/project","query":"main","limit":50,"_meta":{"traceparent":"00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01"}}"#;
const SINCE: &str = r#"{"cursor":"Zq3x_9Lm2Pa0:1234567"}"#;

#[expect(
    clippy::panic,
    reason = "a bench cannot measure a call that does not parse"
)]
fn must<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("the bench's input failed: {error}"))
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    bench.measure("parse files/search", CALL, || {
        black_box(must(Request::parse(
            "_ai.localix/files/search",
            Some(black_box(SEARCH)),
        )));
    });
    bench.measure("parse sessions/since", CALL, || {
        black_box(must(Request::parse(
            "_ai.localix/sessions/since",
            Some(black_box(SINCE)),
        )));
    });
    let cursor = must(Cursor::try_from("Zq3x_9Lm2Pa0:1234567".to_owned()));
    bench.measure("cursor to text", CURSOR, || {
        black_box(black_box(&cursor).to_string());
    });
    bench.measure("cursor from text", CURSOR, || {
        black_box(must(Cursor::try_from(
            black_box("Zq3x_9Lm2Pa0:1234567").to_owned(),
        )));
    });
    bench.finish()
}
