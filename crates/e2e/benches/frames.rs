//! Sealing and opening a frame (V7), under the workspace's budget gate (`localixd-bench`):
//! 200 B (an ACP update, sent as it is), 4 KiB (a tool result, deflated), 1 MiB deflated and
//! 1 MiB that does not deflate (sent as it is after trying). `seal/*` is one frame sealed;
//! `roundtrip/*` is one frame sealed and opened by the other end (an open needs the frame of its
//! next nonce, so it is measured with the seal that makes it; open alone is the difference).
//!
//! The budgets are what a stream may spend per message, argued from what waits on it: a message
//! up to a few KiB (nearly all ACP traffic) within a few microseconds, far under the web's 16 ms
//! frame; a message of 1 MiB within a fraction of the ~80 ms a 100 Mbit/s link takes to carry
//! it, and 1 MiB that does not deflate (the worst case: the whole deflate is tried, then thrown
//! away) within half of that. The figures beside each are
//! the medians measured on the machine that set it (Apple M-series laptop, 2026-11-28, `cargo
//! bench -p localixd-e2e --bench frames`).

#![allow(
    missing_docs,
    clippy::unwrap_used,
    reason = "a benchmark: a broken setup is its failure"
)]

use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_e2e::{CipherState, FrameOptions, Opener, Sealer};

const KEY: [u8; 32] = [0x42; 32];

/// A body of the benchmark: its size, whether it deflates, and the budgets of a seal and of a
/// seal with its open.
struct Case {
    seal: &'static str,
    roundtrip: &'static str,
    n: usize,
    compressible: bool,
    seal_budget: Duration,
    roundtrip_budget: Duration,
}

/// The budgets, as data. Measured medians in the comments.
const CASES: [Case; 4] = [
    // seal 1.3 us; roundtrip 2.6 us
    Case {
        seal: "seal/200B",
        roundtrip: "roundtrip/200B",
        n: 200,
        compressible: true,
        seal_budget: Duration::from_micros(5),
        roundtrip_budget: Duration::from_micros(10),
    },
    // seal 7.3 us; roundtrip 11.2 us
    Case {
        seal: "seal/4KiB",
        roundtrip: "roundtrip/4KiB",
        n: 4096,
        compressible: true,
        seal_budget: Duration::from_micros(50),
        roundtrip_budget: Duration::from_micros(100),
    },
    // seal 0.72 ms; roundtrip 0.84 ms
    Case {
        seal: "seal/1MiB",
        roundtrip: "roundtrip/1MiB",
        n: 1 << 20,
        compressible: true,
        seal_budget: Duration::from_millis(5),
        roundtrip_budget: Duration::from_millis(6),
    },
    // seal 17 ms; roundtrip 22 ms (the whole level-6 deflate is tried)
    Case {
        seal: "seal/1MiB-noise",
        roundtrip: "roundtrip/1MiB-noise",
        n: 1 << 20,
        compressible: false,
        seal_budget: Duration::from_millis(40),
        roundtrip_budget: Duration::from_millis(40),
    },
];

/// The bodies measured: a JSON-RPC line repeated, or
/// xorshift32 noise that does not deflate.
fn body(n: usize, compressible: bool) -> Vec<u8> {
    if compressible {
        let line = br#"{"jsonrpc":"2.0","method":"session/update","params":{"n":1}} "#;
        return line.iter().copied().cycle().take(n).collect();
    }
    let mut state = 7_u32;
    (0..n)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect()
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    for case in CASES {
        let bytes = body(case.n, case.compressible);
        let mut sealer = Sealer::new(CipherState::new(&KEY), FrameOptions::default());
        bench.measure(case.seal, case.seal_budget, || {
            black_box(sealer.seal(black_box(&bytes)).unwrap());
        });
        let mut sender = Sealer::new(CipherState::new(&KEY), FrameOptions::default());
        let mut receiver = Opener::new(CipherState::new(&KEY), FrameOptions::default());
        bench.measure(case.roundtrip, case.roundtrip_budget, || {
            let frame = sender.seal(black_box(&bytes)).unwrap();
            black_box(receiver.open(frame).unwrap());
        });
    }
    bench.finish()
}
