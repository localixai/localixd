//! One client frame through the core, with budgets (V7): the frame parsed at the core's edge,
//! routed, gated and answered, every effect carried out by the test kit's fake world and what
//! follows fed back until nothing is left. The fixture is the simulation's own run
//! (`localixd_testkit::Run`), so it follows the core as the core changes; `cargo bench -p
//! localixd-core` fails when a median is over its budget, and `cargo test --benches` (the gate)
//! fails when the fixture does not hold.
//!
//! The budgets: the core is one task for every connection (P2), so what one frame costs is what
//! every other client waits. A phone on the link sends a few calls a frame of its screen (16 ms)
//! and a daemon serves a handful of clients; 50 µs a call keeps ten clients' bursts of ten calls
//! under a third of one frame. A `session/new` is several inputs (the client's call, the folder's
//! real path, the harness's answer, the store's id, the list's) and gets three calls' budget.
//! Measured on an Apple M5 laptop (2026-11-28, criterion medians): see `README.md`, "Evidence".

use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_testkit::{Op, Run};

const CALL: Duration = Duration::from_micros(50);
const SESSION: Duration = Duration::from_micros(150);

/// One client step, and everything it sets off, delivered in order.
fn step(run: &mut Run, op: Op) -> usize {
    run.apply(op);
    run.settle_in_order();
    run.core().sessions().len()
}

fn holds(run: &mut Run) {
    let before = run.core().sessions().len();
    assert_eq!(
        step(run, Op::New(0)),
        before + 1,
        "the bench's fixture failed: no session made"
    );
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    let mut run = Run::quiet(1);
    step(&mut run, Op::Open);
    step(&mut run, Op::Initialize(0));
    // The harness started and answered `initialize` once, as before the first session.
    holds(&mut run);

    bench.measure("client frame: initialize", CALL, || {
        black_box(step(&mut run, Op::Initialize(0)));
    });
    bench.measure("client frame: method not found", CALL, || {
        black_box(step(&mut run, Op::Unknown(0)));
    });
    bench.measure("session/new through the core", SESSION, || {
        black_box(step(&mut run, Op::New(0)));
    });
    holds(&mut run);
    bench.finish()
}
