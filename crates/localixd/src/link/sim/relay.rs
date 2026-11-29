//! The simulation's relay: a [`Wire`] whose every dial plays a script the seed rolls when the
//! keeper dials. The link's own socket is refused (400, 401, 503…), fails, hangs past the dial
//! timeout, or opens and then pings, asks for streams (ids good and bad), sends noise, closes,
//! or goes silent; a stream fails, hangs, opens, and a spare is taken or closed unused. Every
//! delay is at least a millisecond and never lands on the keeper's own deadlines, so what the
//! keeper does at a moment is decided by what came before it. What happens is logged, with
//! its moment on the paused clock, in the order it happens.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use localixd_link::status::LinkStatus;
use localixd_link::{Control, DialFailure, StreamEvent};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;
use tokio::time::{Duration, Instant, sleep};

use super::super::stream::Order;
use super::super::wire::{Wire, Written};
use super::super::{KeeperMail, control, stream};

/// What the relay saw or did, as the model reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Seen {
    Dial(u64),
    Opened(u64),
    Failed(u64, String),
    Ended(u64, String),
    Heard(u64),
    Aborted(u64),
    Stream {
        key: u64,
        spare: bool,
    },
    StreamOpened(u64),
    StreamGone(u64),
    Taken(u64),
    Closed(u64),
    Status {
        state: String,
        error: Option<String>,
    },
}

/// The log of a run: each thing seen at its millisecond.
#[derive(Debug, Clone)]
pub(super) struct Log {
    origin: Instant,
    to: mpsc::Sender<(u64, Seen)>,
    full: Arc<AtomicBool>,
}

impl Log {
    pub(super) fn new(origin: Instant, to: mpsc::Sender<(u64, Seen)>) -> Self {
        Self {
            origin,
            to,
            full: Arc::new(AtomicBool::new(false)),
        }
    }

    fn seen(&self, seen: Seen) {
        let at = u64::try_from(self.origin.elapsed().as_millis()).unwrap();
        // Full is past the run's bound on events (`super::MOST_EVENTS`): the run ends there and
        // fails its seed. Closed only once the run is read, when the runtime drops the rest.
        if let Err(mpsc::error::TrySendError::Full(_)) = self.to.try_send((at, seen)) {
            self.full.store(true, Ordering::Relaxed);
        }
    }

    /// Whether the run saw more than its bound of events.
    pub(super) fn overflowed(&self) -> bool {
        self.full.load(Ordering::Relaxed)
    }
}

/// `SplitMix64`: the relay's dice, the seed's alone.
pub(super) struct Dice(u64);

impl Dice {
    pub(super) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `low..=high`.
    fn within(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low + 1)
    }

    /// True `percent` times in a hundred.
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// A delay of `low..=high` ms that does not end on `avoid` ms (the keeper's deadline then).
fn delay(dice: &mut Dice, low: u64, high: u64, avoid: u64) -> u64 {
    let ms = dice.within(low, high);
    if ms == avoid { ms + 1 } else { ms }
}

/// One step of an open link's life.
enum Step {
    Ping,
    Open(String),
    Noise,
    Close(String),
}

/// How a dial of the link answers (none: it hangs) and, once open, its steps.
type Script = (Option<(u64, Control)>, Vec<(u64, Step)>);

/// The relay.
pub(super) struct Relay {
    pub(super) dice: Dice,
    pub(super) log: Log,
}

/// Marks the dial's task: one dropped while still armed was aborted by the keeper.
struct Watch {
    dial: u64,
    armed: Option<Log>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(log) = self.armed.take() {
            log.seen(Seen::Aborted(self.dial));
        }
    }
}

impl Relay {
    /// The script of one dial of the link: how it answers, then the open link's steps.
    fn control_script(&mut self) -> Script {
        let d = &mut self.dice;
        let answer = match d.next() % 100 {
            0..15 => {
                let status = [400, 400, 401, 403, 502, 503][usize::try_from(d.next() % 6).unwrap()];
                Some((
                    delay(d, 1, 3000, 0),
                    Control::Failed(DialFailure::Status(status)),
                ))
            }
            15..25 => {
                let said = DialFailure::Said("connection refused".to_owned());
                Some((delay(d, 1, 3000, 0), Control::Failed(said)))
            }
            25..35 => None,
            _ => Some((delay(d, 1, 14_000, 10_000), Control::Opened)),
        };
        let mut steps = Vec::new();
        for _ in 0..d.within(0, 40) {
            // Mostly inside the silence; now and then past it, and the keeper drops the link.
            let gap = if d.chance(4) {
                delay(d, 1, 75_000, 60_000)
            } else {
                d.within(1, 40_000)
            };
            let step = match d.next() % 100 {
                0..60 => Step::Ping,
                60..75 => Step::Open(format!("{{\"open\":\"client-{:04}\"}}", d.within(0, 9999))),
                75..80 => Step::Open("{\"open\":\"no\"}".to_owned()),
                80..88 => Step::Noise,
                _ => Step::Close(
                    ["closed 1000", "closed 1006", "closed 4401"]
                        [usize::try_from(d.next() % 3).unwrap()]
                    .to_owned(),
                ),
            };
            steps.push((gap, step));
        }
        (answer, steps)
    }
}

impl Wire for Relay {
    fn control(&mut self, dialing: control::Dialing) -> AbortHandle {
        let dial = dialing.dial.get();
        self.log.seen(Seen::Dial(dial));
        let (answer, steps) = self.control_script();
        let log = self.log.clone();
        let mut watch = Watch {
            dial,
            armed: Some(self.log.clone()),
        };
        tokio::spawn(async move {
            let tell = |event| {
                dialing.keeper.send(KeeperMail::Control {
                    generation: dialing.generation,
                    dial: dialing.dial,
                    event,
                })
            };
            let Some((after, answer)) = answer else {
                return std::future::pending().await;
            };
            sleep(Duration::from_millis(after)).await;
            let opened = answer == Control::Opened;
            log.seen(match &answer {
                Control::Failed(DialFailure::Status(status)) => {
                    Seen::Failed(dial, status.to_string())
                }
                Control::Failed(_) => Seen::Failed(dial, "said".to_owned()),
                _ => Seen::Opened(dial),
            });
            if !opened {
                drop(watch.armed.take());
            }
            drop(tell(answer).await);
            if !opened {
                return;
            }
            for (gap, step) in steps {
                sleep(Duration::from_millis(gap)).await;
                let event = match step {
                    Step::Ping => Control::Heard,
                    Step::Open(text) => Control::Text(text),
                    Step::Noise => Control::Text("not json".to_owned()),
                    Step::Close(reason) => {
                        log.seen(Seen::Ended(dial, reason.clone()));
                        drop(watch.armed.take());
                        drop(tell(Control::Ended(reason)).await);
                        return;
                    }
                };
                log.seen(Seen::Heard(dial));
                drop(tell(event).await);
            }
            // Silent from here on: only the keeper's silence deadline ends it.
            std::future::pending::<()>().await;
        })
        .abort_handle()
    }

    fn stream(&mut self, dialing: stream::Dialing) -> mpsc::Sender<Order> {
        let (key, spare) = (dialing.key, dialing.spare);
        self.log.seen(Seen::Stream {
            key: key.get(),
            spare,
        });
        let d = &mut self.dice;
        let fate = d.next() % 100;
        let (answer, life) = (d.within(1, 5000), d.within(1, 90_000));
        let taken = d.chance(60);
        let (orders, mut heard) = mpsc::channel(4);
        let log = self.log.clone();
        tokio::spawn(async move {
            let tell = |event| {
                dialing.keeper.send(KeeperMail::Stream {
                    generation: dialing.generation,
                    key,
                    event,
                })
            };
            let mut stage = 0;
            loop {
                let wait = match (fate, stage) {
                    (0..10, 0) => Duration::MAX,
                    (_, 0) => Duration::from_millis(answer),
                    (_, _) => Duration::from_millis(life),
                };
                tokio::select! {
                    order = heard.recv() => match order {
                        Some(Order::Adopt) => continue,
                        Some(Order::Close) | None => {
                            log.seen(Seen::Closed(key.get()));
                            drop(tell(StreamEvent::Ended).await);
                            return;
                        }
                    },
                    () = sleep(wait.min(Duration::from_secs(1 << 30))) => {}
                }
                let event = match (fate, stage) {
                    (10..30, 0) => StreamEvent::Failed(DialFailure::Status(404)),
                    (_, 0) => StreamEvent::Opened,
                    (_, 1) if spare && taken => StreamEvent::FirstFrame,
                    (_, _) => StreamEvent::Ended,
                };
                log.seen(match event {
                    StreamEvent::Opened => Seen::StreamOpened(key.get()),
                    StreamEvent::FirstFrame => Seen::Taken(key.get()),
                    StreamEvent::Failed(_) | StreamEvent::Ended => Seen::StreamGone(key.get()),
                });
                let last = matches!(event, StreamEvent::Failed(_) | StreamEvent::Ended);
                drop(tell(event).await);
                if last {
                    return;
                }
                stage += 1;
            }
        });
        orders
    }

    fn status(&mut self, _path: std::path::PathBuf, text: String) -> Written {
        let status = LinkStatus::parse(&text).expect("the keeper writes a status it can read");
        let state = serde_json::from_str::<serde_json::Value>(&text).unwrap()["state"]
            .as_str()
            .unwrap()
            .to_owned();
        let error = status.last_error.map(|last| last.reason);
        self.log.seen(Seen::Status { state, error });
        Box::pin(std::future::ready(Ok(())))
    }
}
