//! The model the keeper's run is held to, read from the relay's log in order: one dial at a
//! time; the first at once, each next one at the moment of the drop plus a wait from half to all
//! of a doubling wait (1 s to 30 s, back to 1 s after an up); a dial with no answer given up at
//! exactly 10 s; an open link dropped at exactly 60 s after the last thing heard, and never
//! while something is heard sooner; the status file written once at the start and then exactly
//! once per real up or down (a refused report said once until the next up), with that state and
//! reason; at most one spare out, and none dialled while the link is not up.

use localixd_link::{NO_ANSWER, REPORT_REFUSED};

use super::relay::Seen;

/// Dials given up after this long without an answer (`Settings::new`).
const DIAL_TIMEOUT: u64 = 10_000;
/// An open link dropped after this long with nothing heard (`LINK_SILENCE`).
const SILENCE: u64 = 60_000;

#[derive(Debug, Clone, Copy)]
enum Line {
    /// Down since `down`: the next dial is due within `low..=high` of it.
    Waiting {
        down: u64,
        low: u64,
        high: u64,
    },
    Dialling {
        dial: u64,
        at: u64,
    },
    Up {
        dial: u64,
        last: u64,
    },
}

/// What a run did, for the report and to show the run covered every path.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Counts {
    pub dials: u64,
    pub ups: u64,
    pub given_up: u64,
    pub silent: u64,
    pub spares: u64,
}

struct Model {
    line: Line,
    downs: u32,
    refused: bool,
    error: Option<String>,
    spare: Option<u64>,
    status: Vec<(u64, String, Option<String>)>,
    counts: Counts,
}

impl Model {
    /// The link went down at `at` for `reason`: the redial armed, the drop said unless it is a
    /// refused report said already.
    fn down(&mut self, at: u64, reason: &str) {
        let wait = (1000_u64 << self.downs.min(5)).min(30_000);
        self.downs += 1;
        self.line = Line::Waiting {
            down: at,
            low: wait.div_ceil(2),
            high: wait,
        };
        let refused = reason == REPORT_REFUSED;
        if !(refused && self.refused) {
            self.error = Some(reason.to_owned());
            self.status
                .push((at, "down".to_owned(), self.error.clone()));
        }
        self.refused = refused;
    }

    /// A deadline passed at `at` with nothing done for it.
    fn overdue(&self, at: u64) -> Result<(), String> {
        match self.line {
            Line::Waiting { down, high, .. } if at > down + high => {
                Err(format!("no redial by {} ms", down + high))
            }
            Line::Dialling { at: dialled, .. } if at > dialled + DIAL_TIMEOUT => {
                Err(format!("the dial of {dialled} ms was not given up"))
            }
            Line::Up { last, .. } if at > last + SILENCE => {
                Err(format!("the link silent since {last} ms was not dropped"))
            }
            Line::Waiting { .. } | Line::Dialling { .. } | Line::Up { .. } => Ok(()),
        }
    }

    fn control(&mut self, at: u64, n: u64, seen: &Seen) -> Result<(), String> {
        match self.line {
            Line::Waiting { down, low, high } if matches!(seen, Seen::Dial(_)) => {
                let due = if self.counts.dials == 0 {
                    0..=0
                } else {
                    down + low..=down + high
                };
                if !due.contains(&at) {
                    return Err(format!("dial {n} at {at} ms, due in {due:?}"));
                }
                self.counts.dials += 1;
                self.line = Line::Dialling { dial: n, at };
            }
            Line::Dialling { dial, at: dialled } if n == dial => match seen {
                Seen::Opened(_) => {
                    self.line = Line::Up { dial, last: at };
                    (self.downs, self.refused) = (0, false);
                    self.counts.ups += 1;
                    self.status.push((at, "up".to_owned(), self.error.clone()));
                }
                Seen::Failed(_, said) => self.down(at, &failure(said)),
                Seen::Aborted(_) if at == dialled + DIAL_TIMEOUT => {
                    self.counts.given_up += 1;
                    self.down(at, NO_ANSWER);
                }
                _ => return Err(format!("{seen:?} at {at} ms on a dial out since {dialled}")),
            },
            Line::Up { dial, last } if n == dial => match seen {
                Seen::Heard(_) => self.line = Line::Up { dial, last: at },
                Seen::Ended(_, reason) => self.down(at, reason),
                Seen::Aborted(_) if at == last + SILENCE => {
                    self.counts.silent += 1;
                    self.down(at, &format!("nothing heard for {SILENCE} ms"));
                }
                _ => return Err(format!("{seen:?} at {at} ms on a link up since {last}")),
            },
            Line::Waiting { .. } | Line::Dialling { .. } | Line::Up { .. } => {
                return Err(format!("{seen:?} at {at} ms in {:?}", self.line));
            }
        }
        Ok(())
    }

    fn stream(&mut self, at: u64, seen: &Seen) -> Result<(), String> {
        match *seen {
            Seen::Stream { key, spare: true } => {
                if !matches!(self.line, Line::Up { .. }) {
                    return Err(format!("spare {key} dialled at {at} ms with the link down"));
                }
                if let Some(held) = self.spare.replace(key) {
                    return Err(format!(
                        "spare {key} dialled at {at} ms while {held} is out"
                    ));
                }
                self.counts.spares += 1;
            }
            Seen::StreamGone(key) | Seen::Taken(key) | Seen::Closed(key)
                if self.spare == Some(key) =>
            {
                self.spare = None;
            }
            _ => {}
        }
        Ok(())
    }
}

/// The reason the keeper gives a refused or failed dial, as the relay said it.
fn failure(said: &str) -> String {
    match said {
        "said" => "connection refused".to_owned(),
        "400" => REPORT_REFUSED.to_owned(),
        status => format!("the service answered {status}"),
    }
}

/// Holds a run's log to the model; the link was stopped at `stop` ms.
pub(super) fn check(events: &[(u64, Seen)], stop: u64) -> Result<Counts, String> {
    let mut model = Model {
        line: Line::Waiting {
            down: 0,
            low: 0,
            high: 0,
        },
        downs: 0,
        refused: false,
        error: None,
        spare: None,
        status: vec![(0, "off".to_owned(), None)],
        counts: Counts::default(),
    };
    let mut written = Vec::new();
    for (at, seen) in events {
        let at = *at;
        if at >= stop {
            if matches!(
                seen,
                Seen::Dial(_) | Seen::Stream { .. } | Seen::Status { .. }
            ) {
                return Err(format!("{seen:?} at {at} ms, once stopped"));
            }
            continue;
        }
        model.overdue(at)?;
        match seen {
            Seen::Status { state, error } => written.push((at, state.clone(), error.clone())),
            Seen::Stream { .. } | Seen::StreamGone(_) | Seen::Taken(_) | Seen::Closed(_) => {
                model.stream(at, seen)?;
            }
            Seen::StreamOpened(_) => {}
            Seen::Dial(n)
            | Seen::Opened(n)
            | Seen::Failed(n, _)
            | Seen::Ended(n, _)
            | Seen::Heard(n)
            | Seen::Aborted(n) => model.control(at, *n, seen)?,
        }
    }
    model.overdue(stop)?;
    if written != model.status {
        return Err(format!(
            "status written {written:?}, the model says {:?}",
            model.status
        ));
    }
    Ok(model.counts)
}
