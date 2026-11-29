//! A link driven by hand in tests: the moment moves only when a test moves it, and `Due` is fed
//! only when the link's own next moment has come. Dial ids and stream keys are opaque outside
//! the crate, so the run learns them from the effects that name them, the nth one as `n`.

#![allow(dead_code, reason = "each test file uses part of the driver")]

use std::time::Duration;

use localixd_contracts::time::Now;
use localixd_link::{
    Control, DialFailure, DialId, Effect, Input, Link, LinkUrl, Report, Settings, StreamEvent,
    StreamKey,
};

/// The link's address in every script.
pub(crate) const BASE: &str = "wss://remote.example/daemon/link";

/// The default settings, the seed fixed.
pub(crate) fn settings() -> Settings {
    Settings::new(LinkUrl::parse(BASE).unwrap(), 20_261_128)
}

/// A link, its moment, and the ids its effects named.
pub(crate) struct Run {
    pub(crate) link: Link,
    pub(crate) now: u64,
    dials: Vec<DialId>,
    keys: Vec<StreamKey>,
}

impl Run {
    /// A link started at moment 0; the first dial's effects returned.
    pub(crate) fn start(settings: Settings) -> (Self, Vec<Effect>) {
        let mut run = Self {
            link: Link::new(settings),
            now: 0,
            dials: Vec::new(),
            keys: Vec::new(),
        };
        let mut out = Vec::new();
        run.link.start(Now::from_millis(0), &mut out);
        run.learn(&out);
        (run, out)
    }

    fn learn(&mut self, out: &[Effect]) {
        for effect in out {
            match effect {
                Effect::DialControl { dial, .. } => self.dials.push(*dial),
                Effect::DialStream { key, .. } => self.keys.push(*key),
                _ => {}
            }
        }
    }

    /// One input now.
    pub(crate) fn on(&mut self, input: Input) -> Vec<Effect> {
        let mut out = Vec::new();
        self.link.on(Now::from_millis(self.now), input, &mut out);
        self.learn(&out);
        out
    }

    /// The nth dial of the link, from 1.
    pub(crate) fn dial(&self, n: usize) -> DialId {
        self.dials[n - 1]
    }

    /// The nth stream dialled, from 1.
    pub(crate) fn key(&self, n: usize) -> StreamKey {
        self.keys[n - 1]
    }

    pub(crate) fn control(&mut self, dial: usize, event: Control) -> Vec<Effect> {
        self.on(Input::Control(self.dial(dial), event))
    }

    pub(crate) fn stream(&mut self, key: usize, event: StreamEvent) -> Vec<Effect> {
        self.on(Input::Stream(self.key(key), event))
    }

    pub(crate) fn open(&mut self, dial: usize, id: &str) -> Vec<Effect> {
        self.control(dial, Control::Text(format!(r#"{{"open":"{id}"}}"#)))
    }

    /// The moment moves to `millis`, `Due` fed at each due moment on the way.
    pub(crate) fn until(&mut self, millis: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        while let Some(due) = self.link.next_due() {
            if due.as_millis() > millis {
                break;
            }
            self.now = self.now.max(due.as_millis());
            out.extend(self.on(Input::Due));
        }
        self.now = millis;
        out
    }

    /// The moment moves to the next due one, which is fed.
    pub(crate) fn next(&mut self) -> Vec<Effect> {
        self.now = self.link.next_due().unwrap().as_millis();
        self.on(Input::Due)
    }
}

/// The Down reports in `out`, as (reason, retry).
pub(crate) fn downs(out: &[Effect]) -> Vec<(String, Duration)> {
    out.iter()
        .filter_map(|effect| match effect {
            Effect::Report(Report::Down { reason, retry_in }) => Some((reason.clone(), *retry_in)),
            _ => None,
        })
        .collect()
}

/// The step said nothing.
pub(crate) fn nothing(out: impl AsRef<[Effect]>) {
    assert_eq!(out.as_ref(), &[] as &[Effect]);
}

/// A dial the service answered with `status`.
pub(crate) fn failed(status: u16) -> Control {
    Control::Failed(DialFailure::Status(status))
}

/// `<base>/<segment>`.
pub(crate) fn under(segment: &str) -> String {
    format!("{BASE}/{segment}")
}
