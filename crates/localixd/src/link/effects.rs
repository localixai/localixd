//! What the link machine says, carried out: a dial of the link is a task ([`super::control`]) the
//! keeper aborts to give it up or drop the link; a stream is a task ([`super::stream`]) the keeper
//! gives orders to; a report goes to the log and, for the link's own state, to `link.status.json`
//! (the status file first: `link --status` must say what the link is even when the log cannot be
//! written).

use std::sync::Arc;

use localixd_core::{Level, Log};
use localixd_link::{Effect, Report, Target};

use super::keeper::Keeper;
use super::stream::Order;
use super::{control, files, stream};

impl Keeper {
    /// Carries out the machine's effects, in the order it gave them.
    pub(super) async fn carry(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Report(report) => self.report(report).await,
                Effect::DialControl { dial, url } => {
                    let Some(current) = self.current.as_mut() else {
                        continue;
                    };
                    let dialing = control::Dialing {
                        generation: current.generation,
                        dial,
                        url,
                        token: Arc::clone(&current.token),
                        person: Arc::clone(&self.person),
                        keeper: self.own.clone(),
                    };
                    current.controls.insert(dial, self.wire.control(dialing));
                }
                Effect::DropControl(dial) => {
                    if let Some(control) = self
                        .current
                        .as_mut()
                        .and_then(|current| current.controls.remove(&dial))
                    {
                        control.abort();
                    }
                }
                Effect::DialStream { key, url, target } => {
                    let Some(current) = self.current.as_mut() else {
                        continue;
                    };
                    let dialing = stream::Dialing {
                        generation: current.generation,
                        key,
                        url,
                        spare: matches!(target, Target::Spare),
                        token: Arc::clone(&current.token),
                        identity: Arc::clone(&current.identity),
                        keeper: self.own.clone(),
                        mailbox: self.mailbox.clone(),
                        log: self.log,
                    };
                    current.streams.insert(key, self.wire.stream(dialing));
                }
                Effect::CloseStream(key) => {
                    let orders = self
                        .current
                        .as_mut()
                        .and_then(|current| current.streams.remove(&key));
                    if let Some(orders) = orders {
                        let _ended = orders.send(Order::Close).await;
                    }
                }
                Effect::Adopt { key, .. } => {
                    let Some(current) = self.current.as_mut() else {
                        continue;
                    };
                    if let Some(orders) = current.streams.get(&key) {
                        let _ended = orders.send(Order::Adopt).await;
                    }
                }
            }
        }
    }

    /// A report of the machine: the status file for the link's own state (a refused stream
    /// changes nothing there), then the log; never a token or a frame.
    async fn report(&mut self, report: Report) {
        let log = match &report {
            Report::Up => Log::new(Level::Info, "link.state").with("state", "up"),
            Report::Down { reason, retry_in } => Log::new(Level::Info, "link.state")
                .with("state", "down")
                .with("reason", reason)
                .with("retryInMs", retry_in.as_millis()),
            Report::Refused { id, reason } => Log::new(Level::Info, "link.state")
                .with("state", "refused")
                .with("id", id)
                .with("reason", reason),
        };
        if !matches!(report, Report::Refused { .. })
            && let Some(at) = files::wall()
        {
            self.status.report(&report, at);
            self.write_status().await;
        }
        self.log.write(&log);
    }
}
