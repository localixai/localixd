//! A stream's handshake and its frames through the daemon's end (V7, `respond`), under the
//! workspace's budget gate (`localixd-bench`). `reopen/IK` is one whole open: the browser's
//! message 1 written, read by `first`, admitted (message 2 written) and read back by the browser,
//! so it carries both sides' work. `stream/*` is one message each way through a stream: the
//! browser seals a body, the daemon opens it and seals an answer of the same size, the browser
//! opens that.
//!
//! The budgets come from the design's (plan section on the link): the daemon's side of a
//! handshake within 1 ms, so a browser reopening after a drop waits on the network, not on us;
//! one frame within 20 us and about 1 us for each KiB it carries. A reopen does the same work on
//! both sides (eight X25519 operations in all, a key made on each), so its budget is twice the
//! daemon's: 2 ms. A `stream/*` case is two frames each sealed and opened, so twice a frame's:
//! 40 us for 200 B (under 1 KiB) and 2 x (20 + 4) = 48 us for 4 KiB. The figures beside each are
//! the medians measured on the machine that set them (Apple M-series laptop, 2026-11-28,
//! `cargo bench -p localixd-e2e --bench respond`).

#![allow(
    missing_docs,
    clippy::unwrap_used,
    clippy::panic,
    reason = "a benchmark: a broken setup is its failure"
)]

use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_e2e::ik::IkInitiator;
use localixd_e2e::respond::{First, Opened, first};
use localixd_e2e::wire::Header;
use localixd_e2e::{FrameChannel, FrameOptions, KeyPair, Start};

/// One open, both sides: the daemon's channel and the browser's.
fn reopen(browser: &KeyPair, daemon: &KeyPair, prologue: &[u8]) -> (Opened, FrameChannel) {
    let (waiting, one) = IkInitiator::new(Start::new(browser, prologue), &daemon.public())
        .unwrap()
        .write_first(br#"{"jsonrpc":"2.0","id":0,"method":"initialize"}"#)
        .unwrap();
    let First::Open(verdict) = first(daemon, &Header::Open.frame(&one)).unwrap() else {
        panic!("an open read as a pairing");
    };
    let opened = verdict.admit(FrameOptions::default()).unwrap();
    let (session, _) = waiting.read_answer(&opened.reply).unwrap();
    (opened, session.into_channel(FrameOptions::default()))
}

/// A body of `n` bytes: a JSON-RPC line repeated, as the frames bench's.
fn body(n: usize) -> Vec<u8> {
    let line = br#"{"jsonrpc":"2.0","method":"session/update","params":{"n":1}} "#;
    line.iter().copied().cycle().take(n).collect()
}

/// The budgets, as data: (name, body size, budget). Measured medians in the comments.
const STREAM: [(&str, usize, Duration); 2] = [
    // 5.2 us
    ("stream/200B", 200, Duration::from_micros(40)),
    // 22 us (both bodies deflated, both inflated)
    ("stream/4KiB", 4096, Duration::from_micros(48)),
];

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    let (browser, daemon) = (KeyPair::generate().unwrap(), KeyPair::generate().unwrap());
    let prologue = Header::Open.prologue();
    // 260 us for both sides together, so the daemon's half is well under its 1 ms
    bench.measure("reopen/IK", Duration::from_millis(2), || {
        let _both = black_box(reopen(&browser, &daemon, &prologue));
    });
    for (name, n, budget) in STREAM {
        let bytes = body(n);
        let (mut opened, mut near) = reopen(&browser, &daemon, &prologue);
        bench.measure(name, budget, || {
            let sealed = near.seal(black_box(&bytes)).unwrap();
            let heard = opened.channel.open(sealed).unwrap();
            let answer = opened.channel.seal(&heard).unwrap();
            black_box(near.open(answer).unwrap());
        });
    }
    bench.finish()
}
