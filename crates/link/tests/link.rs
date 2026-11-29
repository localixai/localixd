//! The link dialled, dropped, kept alive and reporting the machine, as scripts of the machine:
//! what the service does is an input, what the daemon does an effect.

#![allow(
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm,
    reason = "test code: a broken script is the test's failure"
)]

#[path = "support/run.rs"]
mod support;

use std::time::Duration;

use localixd_link::{
    Control, DialFailure, Effect, NO_ANSWER, REPORT_REFUSED, Report, StreamEvent, Target,
};
use support::{BASE, Run, downs, failed, nothing, settings, under};

fn up_without_spare() -> Run {
    let mut settings = settings();
    settings.spare = false;
    let (mut run, out) = Run::start(settings);
    assert_eq!(
        out,
        [Effect::DialControl {
            dial: run.dial(1),
            url: BASE.to_owned()
        }]
    );
    assert_eq!(
        run.control(1, Control::Opened),
        [Effect::Report(Report::Up)]
    );
    assert!(run.link.is_up());
    run
}

#[test]
fn a_stream_the_service_asks_for_is_dialled_under_the_link_and_adopted() {
    let mut run = up_without_spare();
    let out = run.open(1, "client-0001");
    let key = run.key(1);
    let target = Target::Id(localixd_link::StreamId::parse("client-0001").unwrap());
    assert_eq!(
        out,
        [Effect::DialStream {
            key,
            url: under("client-0001"),
            target: target.clone()
        }]
    );
    assert_eq!(
        run.stream(1, StreamEvent::Opened),
        [Effect::Adopt { key, target }]
    );
}

#[test]
fn an_id_that_is_not_a_stream_id_is_refused_and_nothing_is_dialled() {
    let mut run = up_without_spare();
    assert_eq!(
        run.open(1, "../../etc"),
        [Effect::Report(Report::Refused {
            id: "../../etc".to_owned(),
            reason: "not a stream id".to_owned()
        })]
    );
    let long = "x/".repeat(40);
    let out = run.open(1, &long);
    assert!(
        matches!(&out[..], [Effect::Report(Report::Refused { id, .. })] if id.len() == 32),
        "{out:?}"
    );
    assert!(
        run.link
            .next_due()
            .is_some_and(|due| due.as_millis() == 60_000)
    );
}

#[test]
fn a_dropped_link_is_dialled_again_and_streams_already_open_stay() {
    let mut run = up_without_spare();
    run.open(1, "client-0002");
    run.stream(1, StreamEvent::Opened);
    run.now = 100;
    let out = run.control(1, Control::Ended("closed (1000)".to_owned()));
    let [(reason, retry)] = &downs(&out)[..] else {
        panic!("{out:?}")
    };
    assert_eq!(reason, "closed (1000)");
    assert!((500..=1000).contains(&retry.as_millis()), "{retry:?}");
    assert_eq!(out.len(), 1, "the adopted stream is not closed: {out:?}");
    assert!(!run.link.is_up());
    let redial = run.next();
    assert_eq!(
        redial,
        [Effect::DialControl {
            dial: run.dial(2),
            url: BASE.to_owned()
        }]
    );
    assert_eq!(
        run.control(2, Control::Opened),
        [Effect::Report(Report::Up)]
    );
    // The old dial's events are stale.
    nothing(run.control(1, Control::Ended("late".to_owned())));
    // The stream outlived the drop: it ends on its own and is forgotten.
    nothing(run.stream(1, StreamEvent::Ended));
}

#[test]
fn a_wrong_token_keeps_the_link_down_retrying_on_a_doubling_wait() {
    let (mut run, _) = Run::start(settings());
    let mut most = 1000;
    for n in 1..=8 {
        let out = run.control(n, failed(401));
        let [(reason, retry)] = &downs(&out)[..] else {
            panic!("{out:?}")
        };
        assert_eq!(reason, "the service answered 401");
        let retry = u64::try_from(retry.as_millis()).unwrap();
        assert!(retry * 2 >= most && retry <= most, "{retry} of {most}");
        most = (most * 2).min(30_000);
        assert!(matches!(&run.next()[..], [Effect::DialControl { .. }]));
    }
}

#[test]
fn a_fin_or_a_close_is_down_at_once_with_its_reason() {
    let mut run = up_without_spare();
    let out = run.control(1, Control::Ended("closed (1006)".to_owned()));
    assert_eq!(downs(&out)[0].0, "closed (1006)");
    run.next();
    let out = run.control(2, Control::Ended("closed as it opened".to_owned()));
    assert_eq!(downs(&out)[0].0, "closed as it opened");
}

#[test]
fn a_dial_that_does_not_answer_is_given_up_and_dialled_again() {
    let (mut run, _) = Run::start(settings());
    assert_eq!(run.link.next_due().unwrap().as_millis(), 10_000);
    let out = run.until(10_000);
    assert_eq!(out[0], Effect::DropControl(run.dial(1)));
    assert_eq!(downs(&out)[0].0, NO_ANSWER);
    assert!(matches!(&run.next()[..], [Effect::DialControl { .. }]));
}

#[test]
fn a_service_that_never_talks_is_down_after_the_silence() {
    let mut run = up_without_spare();
    let out = run.until(60_000);
    assert_eq!(out[0], Effect::DropControl(run.dial(1)));
    assert_eq!(downs(&out)[0].0, "nothing heard for 60000 ms");
}

#[test]
fn stays_up_while_the_service_pings_or_sends_frames() {
    let mut run = up_without_spare();
    for at in (30_000..=600_000).step_by(30_000) {
        nothing(run.until(at));
        let event = if at % 60_000 == 0 {
            Control::Heard
        } else {
            Control::Text("{}".to_owned())
        };
        nothing(run.control(1, event));
    }
    assert!(run.link.is_up());
    // Then silent: down one silence after the last thing heard.
    nothing(run.until(659_999));
    assert_eq!(downs(&run.until(660_000)).len(), 1);
}

#[test]
fn a_refused_report_is_said_once_while_the_backoff_goes_on() {
    let (mut run, _) = Run::start(settings());
    let mut said = Vec::new();
    for n in 1..=4 {
        said.extend(downs(&run.control(n, failed(400))));
        run.next();
    }
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].0, REPORT_REFUSED);
    // Another failure, then the refusal again: said again.
    said.extend(downs(&run.control(5, failed(503))));
    run.next();
    said.extend(downs(&run.control(6, failed(400))));
    run.next();
    assert_eq!(said.len(), 3);
    // Up resets it.
    run.control(7, Control::Opened);
    run.control(7, Control::Ended("closed (1012)".to_owned()));
    run.next();
    assert_eq!(downs(&run.control(8, failed(400))).len(), 1);
}

#[test]
fn a_relayed_stream_the_service_closes_is_a_close_and_the_link_stays_up() {
    let mut run = up_without_spare();
    run.open(1, "client-4502");
    run.stream(1, StreamEvent::Opened);
    nothing(run.stream(1, StreamEvent::Ended));
    assert!(run.link.is_up());
}

#[test]
fn a_stream_dial_is_bounded_too() {
    let mut run = up_without_spare();
    run.open(1, "client-slow1");
    run.now = 5000;
    run.open(1, "client-fail1");
    let out = run.stream(
        2,
        StreamEvent::Failed(DialFailure::Said("refused".to_owned())),
    );
    assert_eq!(
        out,
        [Effect::Report(Report::Refused {
            id: "client-fail1".to_owned(),
            reason: "refused".to_owned()
        })]
    );
    let out = run.until(10_000);
    assert_eq!(
        out,
        [
            Effect::CloseStream(run.key(1)),
            Effect::Report(Report::Refused {
                id: "client-slow1".to_owned(),
                reason: NO_ANSWER.to_owned()
            })
        ]
    );
    // A late open of a stream given up is ignored.
    nothing(run.stream(1, StreamEvent::Opened));
}

#[test]
fn stop_closes_everything_and_nothing_follows() {
    let mut run = up_without_spare();
    run.open(1, "client-0001");
    run.stream(1, StreamEvent::Opened);
    run.open(1, "client-0002");
    let out = run.on(localixd_link::Input::Stop);
    assert_eq!(
        out,
        [
            Effect::DropControl(run.dial(1)),
            Effect::CloseStream(run.key(1)),
            Effect::CloseStream(run.key(2)),
        ]
    );
    assert!(!run.link.is_up());
    assert_eq!(run.link.next_due(), None);
    nothing(run.stream(2, StreamEvent::Opened));
    nothing(run.control(1, Control::Ended("closed (1000)".to_owned())));
    nothing(run.until(1_000_000));
}

#[test]
fn stop_while_waiting_drops_nothing_and_dials_no_more() {
    let (mut run, _) = Run::start(settings());
    run.control(1, failed(502));
    nothing(run.on(localixd_link::Input::Stop));
    assert_eq!(run.link.next_due(), None);
    let _ = Duration::ZERO;
}
