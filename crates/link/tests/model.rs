//! The link against its model (V1): any order of the link's events, stream events, open texts,
//! `Due` at any moment and Stop keeps the status true, leaks no stream, holds at most one spare,
//! redials within the backoff's bounds and says nothing after Stop (`support/check.rs`). Seeded,
//! so a failure repeats.

#![allow(
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm,
    reason = "test code: a failed property is the test's failure"
)]

#[path = "support/check.rs"]
mod check;

use std::time::Duration;

use check::Model;
use localixd_contracts::time::Now;
use localixd_link::{Control, DialFailure, Input, Link, LinkUrl, Settings, StreamEvent};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

const SEED: u64 = 20_261_128;

/// One thing that happens; picks index into the dials and keys seen so far.
#[derive(Debug, Clone)]
enum Op {
    Advance(u64),
    ToDue,
    Due,
    Control(usize, ControlOp),
    Stream(usize, StreamOp),
    Stop,
}

#[derive(Debug, Clone)]
enum ControlOp {
    Opened,
    Failed(u16),
    Said,
    Open(u8),
    BadOpen,
    Junk,
    Heard,
    Ended,
}

#[derive(Debug, Clone)]
enum StreamOp {
    Opened,
    Failed(u16),
    FirstFrame,
    Ended,
}

fn op() -> impl Strategy<Value = Op> {
    let control = prop_oneof![
        3 => Just(ControlOp::Opened),
        1 => prop_oneof![Just(400_u16), Just(401), Just(503)].prop_map(ControlOp::Failed),
        1 => Just(ControlOp::Said),
        3 => (0_u8..6).prop_map(ControlOp::Open),
        1 => Just(ControlOp::BadOpen),
        1 => Just(ControlOp::Junk),
        2 => Just(ControlOp::Heard),
        2 => Just(ControlOp::Ended),
    ];
    let stream = prop_oneof![
        3 => Just(StreamOp::Opened),
        1 => prop_oneof![Just(403_u16), Just(404)].prop_map(StreamOp::Failed),
        3 => Just(StreamOp::FirstFrame),
        2 => Just(StreamOp::Ended),
    ];
    prop_oneof![
        3 => (0_u64..70_000).prop_map(Op::Advance),
        3 => Just(Op::ToDue),
        2 => Just(Op::Due),
        8 => (any::<usize>(), control).prop_map(|(pick, op)| Op::Control(pick, op)),
        6 => (any::<usize>(), stream).prop_map(|(pick, op)| Op::Stream(pick, op)),
        1 => Just(Op::Stop),
    ]
}

fn settings() -> impl Strategy<Value = Settings> {
    (
        any::<bool>(),
        1_u64..5000,
        0_u64..60_000,
        1_u64..20_000,
        1_u64..90_000,
        any::<u64>(),
    )
        .prop_map(|(spare, first, more, dial, silence, seed)| {
            let mut settings = Settings::new(LinkUrl::parse("wss://r.example/link").unwrap(), seed);
            settings.spare = spare;
            settings.retry_first = Duration::from_millis(first);
            settings.retry_max = Duration::from_millis(first + more);
            settings.dial_timeout = Duration::from_millis(dial);
            settings.silence = Duration::from_millis(silence);
            settings
        })
}

fn control(op: &ControlOp) -> Control {
    match op {
        ControlOp::Opened => Control::Opened,
        ControlOp::Failed(status) => Control::Failed(DialFailure::Status(*status)),
        ControlOp::Said => Control::Failed(DialFailure::Said("refused".to_owned())),
        ControlOp::Open(n) => Control::Text(format!(r#"{{"open":"client-000{n}"}}"#)),
        ControlOp::BadOpen => Control::Text(r#"{"open":"../../etc/passwd"}"#.to_owned()),
        ControlOp::Junk => Control::Text("{\"hello\":1}".to_owned()),
        ControlOp::Heard => Control::Heard,
        ControlOp::Ended => Control::Ended("closed (1006)".to_owned()),
    }
}

fn stream(op: &StreamOp) -> StreamEvent {
    match op {
        StreamOp::Opened => StreamEvent::Opened,
        StreamOp::Failed(status) => StreamEvent::Failed(DialFailure::Status(*status)),
        StreamOp::FirstFrame => StreamEvent::FirstFrame,
        StreamOp::Ended => StreamEvent::Ended,
    }
}

/// Mostly the latest dial or key, sometimes an older one.
fn pick<T: Copy>(seen: &[T], pick: usize) -> Option<T> {
    let latest = seen.len().checked_sub(1)?;
    let at = if pick.is_multiple_of(3) {
        pick % seen.len()
    } else {
        latest
    };
    seen.get(at).copied()
}

fn run(settings: Settings, ops: &[Op]) -> Result<(), String> {
    let mut model = Model::new(&settings);
    let mut link = Link::new(settings);
    let mut now = 0_u64;
    let mut out = Vec::new();
    link.start(Now::from_millis(now), &mut out);
    model.step(None, false, &out, &link)?;
    for op in ops {
        let input = match op {
            Op::Advance(by) => {
                now += by;
                continue;
            }
            Op::ToDue => {
                let Some(due) = link.next_due() else { continue };
                now = now.max(due.as_millis());
                Input::Due
            }
            Op::Due => Input::Due,
            Op::Control(at, op) => {
                let Some(dial) = pick(&model.dials, *at) else {
                    continue;
                };
                Input::Control(dial, control(op))
            }
            Op::Stream(at, op) => {
                let Some(key) = pick(&model.keys, *at) else {
                    continue;
                };
                Input::Stream(key, stream(op))
            }
            Op::Stop => Input::Stop,
        };
        let was_up = link.is_up();
        out.clear();
        link.on(Now::from_millis(now), input.clone(), &mut out);
        model
            .step(Some(&input), was_up, &out, &link)
            .map_err(|why| format!("at {now} on {input:?}: {why}"))?;
    }
    Ok(())
}

proptest! {
    #![proptest_config(Config {
        cases: 512,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        ..Config::default()
    })]

    #[test]
    fn any_order_of_events_keeps_the_model(settings in settings(), ops in prop::collection::vec(op(), 0..160)) {
        if let Err(why) = run(settings, &ops) {
            prop_assert!(false, "{}", why);
        }
    }
}
