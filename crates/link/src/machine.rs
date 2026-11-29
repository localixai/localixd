//! The link itself as a machine: dialled at the start and again after every drop on the backoff,
//! each dial given up after the dial timeout, an open link watched until it ends or is silent too
//! long. Client streams and the spare are in
//! `streams.rs`; they outlive a drop of the link.

use std::collections::BTreeMap;

use localixd_contracts::time::Now;

use crate::backoff::{Backoff, millis};
use crate::io::{Control, DialFailure, DialId, Effect, Input, Report, Settings};
use crate::streams::{Spare, Stream};

/// A 400 is the service refusing the machine's report: a daemon older or newer than the
/// service, which waiting alone does not mend, so it says to update.
pub const REPORT_REFUSED: &str = "the service refused the machine report (400): update localixd";

/// Why a dial that did not answer in time was given up.
pub const NO_ANSWER: &str = "no answer in time";

/// Where the link's own socket is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    /// Not started.
    Idle,
    /// Down, dialled again at `at`.
    Waiting { at: Now },
    /// A dial out, given up at `give_up`.
    Dialling { dial: DialId, give_up: Now },
    /// Open and watched; dropped at `silent_at` unless something is heard first.
    Up { dial: DialId, silent_at: Now },
    /// Stopped for good.
    Stopped,
}

/// The link to a service: feed it inputs with their moments, do the effects it names, and
/// call [`Link::on`] with [`Input::Due`] at [`Link::next_due`].
#[derive(Debug)]
pub struct Link {
    pub(crate) settings: Settings,
    line: Line,
    dials: u64,
    backoff: Backoff,
    /// A refused report was said since the last up (`downSayer`): said once, not every redial.
    refused_said: bool,
    pub(crate) keys: u64,
    pub(crate) streams: BTreeMap<crate::io::StreamKey, Stream>,
    pub(crate) spare: Spare,
}

/// Why a dial of the link failed, for the log (`dialFailure`).
fn control_failure(failure: DialFailure) -> String {
    match failure {
        DialFailure::Status(400) => REPORT_REFUSED.to_owned(),
        DialFailure::Status(status) => format!("the service answered {status}"),
        DialFailure::Said(said) => said,
    }
}

impl Link {
    /// A link not dialled yet: [`Link::start`] dials it.
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        let backoff = Backoff::new(settings.retry_first, settings.retry_max, settings.seed);
        Self {
            settings,
            line: Line::Idle,
            dials: 0,
            backoff,
            refused_said: false,
            keys: 0,
            streams: BTreeMap::new(),
            spare: Spare::default(),
        }
    }

    /// The first dial, now; nothing once started or stopped.
    pub fn start(&mut self, now: Now, out: &mut Vec<Effect>) {
        if self.line == Line::Idle {
            self.dial(now, out);
        }
    }

    /// One input at `now`; what it asks for is appended to `out`, in order.
    pub fn on(&mut self, now: Now, input: Input, out: &mut Vec<Effect>) {
        if self.line == Line::Stopped {
            return;
        }
        match input {
            Input::Control(dial, event) => self.on_control(now, dial, event, out),
            Input::Stream(key, event) => self.on_stream(now, key, event, out),
            Input::Due => self.on_due(now, out),
            Input::Stop => self.stop(out),
        }
    }

    /// The next moment the machine must be told [`Input::Due`]: a redial, a dial given up, the
    /// silence passed; `None` when nothing waits. One moment, never a period (E5).
    #[must_use]
    pub fn next_due(&self) -> Option<Now> {
        let line = match self.line {
            Line::Waiting { at } => Some(at),
            Line::Dialling { give_up, .. } => Some(give_up),
            Line::Up { silent_at, .. } => Some(silent_at),
            Line::Idle | Line::Stopped => None,
        };
        line.into_iter().chain(self.stream_deadlines()).min()
    }

    /// Whether the link's own socket is open now: true from the [`Report::Up`] to the next
    /// [`Report::Down`] or stop.
    #[must_use]
    pub fn is_up(&self) -> bool {
        matches!(self.line, Line::Up { .. })
    }

    /// Whether the link stopped: every later input is ignored.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.line == Line::Stopped
    }

    fn dial(&mut self, now: Now, out: &mut Vec<Effect>) {
        self.dials += 1;
        let dial = DialId(self.dials);
        self.line = Line::Dialling {
            dial,
            give_up: now.after(self.settings.dial_timeout),
        };
        out.push(Effect::DialControl {
            dial,
            url: self.settings.base.as_str().to_owned(),
        });
    }

    fn on_control(&mut self, now: Now, dial: DialId, event: Control, out: &mut Vec<Effect>) {
        match self.line {
            Line::Dialling { dial: current, .. } if current == dial => match event {
                Control::Opened => self.hold(now, dial, out),
                Control::Failed(failure) => self.again(now, control_failure(failure), out),
                Control::Ended(reason) => self.again(now, reason, out),
                Control::Text(_) | Control::Heard => {}
            },
            Line::Up { dial: current, .. } if current == dial => match event {
                Control::Text(text) => {
                    self.heard(now);
                    if let Some(id) = crate::url::open_request(&text) {
                        self.open_stream(now, &id, out);
                    }
                }
                Control::Heard => self.heard(now),
                Control::Ended(reason) => self.again(now, reason, out),
                Control::Failed(_) => {
                    out.push(Effect::DropControl(dial));
                    self.again(now, "the socket failed".to_owned(), out);
                }
                Control::Opened => {}
            },
            Line::Idle
            | Line::Waiting { .. }
            | Line::Dialling { .. }
            | Line::Up { .. }
            | Line::Stopped => {}
        }
    }

    /// The dial opened: watched from now on, `Up` said last, then the spare wanted.
    fn hold(&mut self, now: Now, dial: DialId, out: &mut Vec<Effect>) {
        self.line = Line::Up {
            dial,
            silent_at: now.after(self.settings.silence),
        };
        self.backoff.reset();
        self.refused_said = false;
        out.push(Effect::Report(Report::Up));
        if self.settings.spare {
            self.spare.wanted = true;
            self.fill_spare(now, out);
        }
    }

    /// Something was heard on the open link: the silence deadline moves to `silence` from now.
    fn heard(&mut self, now: Now) {
        if let Line::Up { silent_at, .. } = &mut self.line {
            *silent_at = now.after(self.settings.silence);
        }
    }

    /// The link is down: the unused spare closed, the redial armed, then the drop said.
    fn again(&mut self, now: Now, reason: String, out: &mut Vec<Effect>) {
        self.drop_spare(out);
        let delay = self.backoff.next_delay();
        self.line = Line::Waiting {
            at: now.after(delay),
        };
        let refused = reason == REPORT_REFUSED;
        if !refused || !self.refused_said {
            out.push(Effect::Report(Report::Down {
                reason,
                retry_in: delay,
            }));
        }
        self.refused_said = refused;
    }

    fn on_due(&mut self, now: Now, out: &mut Vec<Effect>) {
        match self.line {
            Line::Waiting { at } if at <= now => self.dial(now, out),
            Line::Dialling { dial, give_up } if give_up <= now => {
                out.push(Effect::DropControl(dial));
                self.again(now, NO_ANSWER.to_owned(), out);
            }
            Line::Up { dial, silent_at } if silent_at <= now => {
                out.push(Effect::DropControl(dial));
                let silence = millis(self.settings.silence);
                self.again(now, format!("nothing heard for {silence} ms"), out);
            }
            Line::Idle
            | Line::Waiting { .. }
            | Line::Dialling { .. }
            | Line::Up { .. }
            | Line::Stopped => {}
        }
        self.give_up_streams(now, out);
    }

    /// No more dials: the unused spare, the link's socket and every stream still known closed.
    fn stop(&mut self, out: &mut Vec<Effect>) {
        self.drop_spare(out);
        match self.line {
            Line::Dialling { dial, .. } | Line::Up { dial, .. } => {
                out.push(Effect::DropControl(dial));
            }
            Line::Idle | Line::Waiting { .. } | Line::Stopped => {}
        }
        self.line = Line::Stopped;
        self.close_streams(out);
    }
}
