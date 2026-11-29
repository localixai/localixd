//! The link against a simulated relay (V2): a seeded script of a service that answers dials late
//! or never, refuses the report, closes as it opens, drops the link with and without a close
//! frame, pings for a while and then goes silent, asks for streams (some ids bad) and takes
//! spares; the moment moves to the next thing that happens. Every step is held to the model
//! (`support/check.rs`), and each seed is run twice to the same effects. One seed replays one
//! run: `LOCALIXD_LINK_SIM_SEED=<n> cargo test -p localixd-link --test sim`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::wildcard_enum_match_arm,
    reason = "test code: a broken run is the test's failure"
)]

#[path = "support/check.rs"]
mod check;

use std::collections::BTreeMap;

use check::Model;
use localixd_contracts::time::Now;
use localixd_link::{
    Control, DialFailure, DialId, Effect, Input, Link, LinkUrl, Settings, StreamEvent, Target,
};

const SEEDS: u64 = 96;
const STEPS: usize = 600;

/// The relay's dice: `SplitMix64`, so the script is the seed's alone.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

/// What the simulated service and the shell will tell the link, by moment.
struct World {
    dice: Dice,
    queue: BTreeMap<(u64, u64), Input>,
    order: u64,
    ids: u64,
}

impl World {
    fn at(&mut self, at: u64, input: Input) {
        self.order += 1;
        self.queue.insert((at, self.order), input);
    }

    /// The service's life on an open link: pings for a while, open requests, then an end.
    fn hold(&mut self, now: u64, dial: DialId) {
        let control = |event| Input::Control(dial, event);
        let mut at = now;
        let pings = self.dice.below(8);
        for _ in 0..pings {
            at += 20_000 + self.dice.below(8_000);
            self.at(at, control(Control::Heard));
            for _ in 0..self.dice.below(3) {
                self.ids += 1;
                let id = if self.dice.chance(10) {
                    "../bad".to_owned()
                } else {
                    format!("client-{:04}", self.ids)
                };
                let offset = self.dice.below(20_000);
                self.at(
                    at + offset,
                    control(Control::Text(format!(r#"{{"open":"{id}"}}"#))),
                );
            }
        }
        let end = at + self.dice.below(30_000);
        let ending = match self.dice.below(4) {
            // A FIN with no close frame, a close, an error.
            0 => Control::Ended("closed (1006)".to_owned()),
            1 => Control::Ended("closed (1012)".to_owned()),
            2 => Control::Failed(DialFailure::Said("the socket failed".to_owned())),
            // Silent from here: the link must find it.
            _ => return,
        };
        self.at(end, control(ending));
    }

    /// The shell and the service answer one effect.
    fn answer(&mut self, now: u64, effect: &Effect) {
        match effect {
            Effect::DialControl { dial, .. } => {
                let at = now + 5 + self.dice.below(800);
                let dial = *dial;
                match self.dice.below(10) {
                    0..=5 => self.at(at, Input::Control(dial, Control::Opened)),
                    6 => self.at(
                        at,
                        Input::Control(dial, Control::Failed(DialFailure::Status(400))),
                    ),
                    7 => self.at(
                        at,
                        Input::Control(dial, Control::Failed(DialFailure::Status(503))),
                    ),
                    8 => self.at(
                        at,
                        Input::Control(dial, Control::Ended("closed as it opened".to_owned())),
                    ),
                    // Never answers: the dial timeout must give it up.
                    _ => {}
                }
            }
            Effect::DialStream { key, target, .. } => {
                let at = now + 5 + self.dice.below(500);
                let key = *key;
                match self.dice.below(10) {
                    0..=6 => {
                        self.at(at, Input::Stream(key, StreamEvent::Opened));
                        if *target == Target::Spare {
                            let event = if self.dice.chance(70) {
                                StreamEvent::FirstFrame
                            } else {
                                StreamEvent::Ended
                            };
                            let later = at + self.dice.below(40_000);
                            self.at(later, Input::Stream(key, event));
                        }
                    }
                    7 | 8 => self.at(
                        at,
                        Input::Stream(key, StreamEvent::Failed(DialFailure::Status(403))),
                    ),
                    _ => {}
                }
            }
            Effect::Adopt { key, .. } => {
                let at = now + self.dice.below(120_000);
                self.at(at, Input::Stream(*key, StreamEvent::Ended));
            }
            Effect::Report(_) | Effect::DropControl(_) | Effect::CloseStream(_) => {}
        }
    }
}

/// One run: its log, one line per step, and the model at its end.
fn simulate(seed: u64) -> Result<(Vec<String>, Model), String> {
    let mut settings = Settings::new(
        LinkUrl::parse("wss://relay.example/daemon/link").map_err(|error| error.to_string())?,
        seed,
    );
    settings.spare = !seed.is_multiple_of(5);
    let mut model = Model::new(&settings);
    let mut link = Link::new(settings);
    let mut world = World {
        dice: Dice(seed ^ 0x5151),
        queue: BTreeMap::new(),
        order: 0,
        ids: 0,
    };
    let stop_at = 200_000 + world.dice.below(1_800_000);
    let mut stop_sent = false;
    let mut log = Vec::with_capacity(STEPS);
    let mut out = Vec::new();
    link.start(Now::from_millis(0), &mut out);
    model.step(None, false, &out, &link)?;
    for effect in &out {
        world.answer(0, effect);
    }
    log.push(format!("0 start {out:?}"));
    for _ in 0..STEPS {
        let event = world.queue.keys().next().copied();
        let due = link.next_due().map(Now::as_millis);
        let (now, input) = match (event, due) {
            _ if !stop_sent
                && event.is_none_or(|(at, _)| at >= stop_at)
                && due.is_none_or(|due| due >= stop_at) =>
            {
                stop_sent = true;
                (stop_at, Input::Stop)
            }
            (Some((at, order)), due) if due.is_none_or(|due| at < due) => {
                (at, world.queue.remove(&(at, order)).unwrap())
            }
            (_, Some(due)) => (due, Input::Due),
            (Some(_) | None, None) => break,
        };
        let was_up = link.is_up();
        out.clear();
        link.on(Now::from_millis(now), input.clone(), &mut out);
        model
            .step(Some(&input), was_up, &out, &link)
            .map_err(|why| format!("at {now} on {input:?}: {why}"))?;
        for effect in &out {
            world.answer(now, effect);
        }
        if let (Input::Control(dial, Control::Opened), true) = (&input, link.is_up()) {
            world.hold(now, *dial);
        }
        log.push(format!("{now} {input:?} {out:?}"));
    }
    Ok((log, model))
}

fn seeds() -> Vec<u64> {
    std::env::var("LOCALIXD_LINK_SIM_SEED")
        .ok()
        .and_then(|seed| seed.parse().ok())
        .map_or_else(|| (0..SEEDS).collect(), |seed| vec![seed])
}

#[test]
fn every_seed_keeps_the_model_and_replays_exactly() {
    for seed in seeds() {
        let replay =
            format!("replay: LOCALIXD_LINK_SIM_SEED={seed} cargo test -p localixd-link --test sim");
        let (log, _) =
            simulate(seed).unwrap_or_else(|why| panic!("seed {seed}: {why}\n  {replay}"));
        let (again, _) = simulate(seed).unwrap();
        assert!(
            log == again,
            "seed {seed}: the same seed gave another run\n  {replay}"
        );
    }
}

#[test]
fn the_runs_reach_what_they_are_meant_to() {
    // Runs that never came up, never dropped or never adopted a stream would pass vacuously.
    let (mut ups, mut downs, mut adopted, mut stopped) = (0, 0, 0, 0);
    for seed in 0..SEEDS {
        let (log, model) = simulate(seed).unwrap();
        ups += model.ups;
        downs += model.downs;
        adopted += model.adopted;
        stopped += usize::from(log.iter().any(|line| line.contains(" Stop ")));
    }
    assert!(
        ups > 100 && downs > 100 && adopted > 100,
        "{ups} {downs} {adopted}"
    );
    assert!(stopped > 0, "no run reached its Stop");
}
