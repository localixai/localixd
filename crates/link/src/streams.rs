//! The link's streams: one dialled for each `{"open": "<id>"}`, and the one spare kept ahead
//! while the link is up. A spare that ends unused, fails or is refused is not dialled again
//! before the next up, so a service that refuses spares costs one dial per link, never a loop;
//! no wait of its own beyond a dial's timeout (E5).

use localixd_contracts::time::Now;

use crate::Link;
use crate::io::{DialFailure, Effect, Report, StreamEvent, StreamKey, Target};
use crate::machine::NO_ANSWER;
use crate::url::StreamId;

/// The spare's path segment under the link (`SPARE_SEGMENT`), and its id in a refusal: never a
/// stream id, which is 8 to 128 characters.
pub const SPARE_SEGMENT: &str = "spare";

/// How much of a refused id is said (`id.slice(0, 32)`).
const SAID_ID_CHARS: usize = 32;

/// Where one stream is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Its dial is out, given up at `give_up`.
    Dialling { give_up: Now },
    /// The spare, open and unused.
    Ready,
    /// A client's stream, its responder started.
    Adopted,
}

/// A stream the link knows, until it ends or is closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stream {
    target: Target,
    phase: Phase,
}

/// The spare's keeper: wanted while the link is up, at most one dialling or ready.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Spare {
    pub(crate) wanted: bool,
    dialling: Option<StreamKey>,
    ready: Option<StreamKey>,
}

/// Why a stream's dial failed, for the log.
fn stream_failure(failure: DialFailure) -> String {
    match failure {
        DialFailure::Status(status) => format!("the service answered {status}"),
        DialFailure::Said(said) => said,
    }
}

/// The id a refusal names.
fn said_id(target: &Target) -> String {
    match target {
        Target::Id(id) => id.as_str().to_owned(),
        Target::Spare => SPARE_SEGMENT.to_owned(),
    }
}

impl Link {
    /// A stream for `id`, `<base>/<id>`; a text that is not a stream id is refused, not dialled.
    pub(crate) fn open_stream(&mut self, now: Now, id: &str, out: &mut Vec<Effect>) {
        match StreamId::parse(id) {
            Ok(id) => {
                let url = self.settings.base.under(id.as_str());
                self.dial_stream(now, url, Target::Id(id), out);
            }
            Err(error) => out.push(Effect::Report(Report::Refused {
                id: id.chars().take(SAID_ID_CHARS).collect(),
                reason: error.to_string(),
            })),
        }
    }

    fn dial_stream(
        &mut self,
        now: Now,
        url: String,
        target: Target,
        out: &mut Vec<Effect>,
    ) -> StreamKey {
        self.keys += 1;
        let key = StreamKey(self.keys);
        let give_up = now.after(self.settings.dial_timeout);
        out.push(Effect::DialStream {
            key,
            url,
            target: target.clone(),
        });
        self.streams.insert(
            key,
            Stream {
                target,
                phase: Phase::Dialling { give_up },
            },
        );
        key
    }

    /// One spare dialled, unless it is not wanted or one is already dialling or ready.
    pub(crate) fn fill_spare(&mut self, now: Now, out: &mut Vec<Effect>) {
        if !self.spare.wanted || self.spare.ready.is_some() || self.spare.dialling.is_some() {
            return;
        }
        let url = self.settings.base.under(SPARE_SEGMENT);
        let key = self.dial_stream(now, url, Target::Spare, out);
        self.spare.dialling = Some(key);
    }

    /// The link is down or stopped: an unused spare is closed, and none is dialled until up.
    pub(crate) fn drop_spare(&mut self, out: &mut Vec<Effect>) {
        self.spare.wanted = false;
        if let Some(key) = self.spare.ready.take() {
            self.streams.remove(&key);
            out.push(Effect::CloseStream(key));
        }
    }

    /// Every stream still known closed and forgotten, dials still out aborted.
    pub(crate) fn close_streams(&mut self, out: &mut Vec<Effect>) {
        out.extend(self.streams.keys().copied().map(Effect::CloseStream));
        self.streams.clear();
        self.spare = Spare::default();
    }

    /// The moments stream dials are given up at.
    pub(crate) fn stream_deadlines(&self) -> impl Iterator<Item = Now> + '_ {
        self.streams
            .values()
            .filter_map(|stream| match stream.phase {
                Phase::Dialling { give_up } => Some(give_up),
                Phase::Ready | Phase::Adopted => None,
            })
    }

    /// Stream dials past their timeout: aborted and refused.
    pub(crate) fn give_up_streams(&mut self, now: Now, out: &mut Vec<Effect>) {
        let late: Vec<StreamKey> = self
            .streams
            .iter()
            .filter_map(|(key, stream)| match stream.phase {
                Phase::Dialling { give_up } if give_up <= now => Some(*key),
                Phase::Dialling { .. } | Phase::Ready | Phase::Adopted => None,
            })
            .collect();
        for key in late {
            out.push(Effect::CloseStream(key));
            self.refuse(key, NO_ANSWER.to_owned(), out);
        }
    }

    /// A stream dial that did not open: forgotten and said.
    fn refuse(&mut self, key: StreamKey, reason: String, out: &mut Vec<Effect>) {
        let Some(stream) = self.streams.remove(&key) else {
            return;
        };
        if self.spare.dialling == Some(key) {
            self.spare.dialling = None;
        }
        out.push(Effect::Report(Report::Refused {
            id: said_id(&stream.target),
            reason,
        }));
    }

    pub(crate) fn on_stream(
        &mut self,
        now: Now,
        key: StreamKey,
        event: StreamEvent,
        out: &mut Vec<Effect>,
    ) {
        let Some(stream) = self.streams.get(&key) else {
            return;
        };
        match (stream.phase, event) {
            (Phase::Dialling { .. }, StreamEvent::Opened) => self.opened(key, out),
            (Phase::Dialling { .. }, StreamEvent::Failed(failure)) => {
                self.refuse(key, stream_failure(failure), out);
            }
            (Phase::Dialling { .. }, StreamEvent::Ended) => {
                self.refuse(key, "closed".to_owned(), out);
            }
            (Phase::Ready, StreamEvent::FirstFrame) => {
                self.spare.ready = None;
                self.set_phase(key, Phase::Adopted);
                out.push(Effect::Adopt {
                    key,
                    target: Target::Spare,
                });
                self.fill_spare(now, out);
            }
            (Phase::Ready, StreamEvent::Ended) => {
                self.spare.ready = None;
                self.streams.remove(&key);
            }
            (Phase::Adopted, StreamEvent::Ended) => {
                self.streams.remove(&key);
            }
            (Phase::Dialling { .. } | Phase::Adopted, StreamEvent::FirstFrame)
            | (Phase::Ready | Phase::Adopted, StreamEvent::Opened | StreamEvent::Failed(_)) => {}
        }
    }

    /// A stream dial opened: a client's is adopted; the spare is held, or closed when it is no
    /// longer wanted or another is ready.
    fn opened(&mut self, key: StreamKey, out: &mut Vec<Effect>) {
        let Some(stream) = self.streams.get(&key) else {
            return;
        };
        match &stream.target {
            Target::Id(_) => {
                out.push(Effect::Adopt {
                    key,
                    target: stream.target.clone(),
                });
                self.set_phase(key, Phase::Adopted);
            }
            Target::Spare => {
                if self.spare.dialling == Some(key) {
                    self.spare.dialling = None;
                }
                if self.spare.wanted && self.spare.ready.is_none() {
                    self.spare.ready = Some(key);
                    self.set_phase(key, Phase::Ready);
                } else {
                    self.streams.remove(&key);
                    out.push(Effect::CloseStream(key));
                }
            }
        }
    }

    fn set_phase(&mut self, key: StreamKey, phase: Phase) {
        if let Some(stream) = self.streams.get_mut(&key) {
            stream.phase = phase;
        }
    }
}
