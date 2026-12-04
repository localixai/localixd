//! A harness whose `limits` have an [`Ask`](crate::io::Ask) is asked by its own program (S8),
//! never on a period (E5): on a client's `refresh`, and on its `list` or `watch` when the figure
//! is missing, past a reset or older than [`FRESH_MS`] and the program was not asked within as
//! long. One ask at a time per harness; the call is answered at once with the board as it is, and
//! the watchers are told when the answer comes.

use localixd_contracts::ids::HarnessId;
use serde_json::Value;

use super::view::past_reset;
use super::{Usage, Waiting};
use crate::World;
use crate::effect::{Level, Log};
use crate::input::StoreAnswer;
use crate::io::{AskFailure, ReadAnswer, ReadCall};
use crate::machine::{self, Caller, Reply};

/// How old a figure may be before a client's `list` or `watch` asks the program again: five
/// minutes, as plan windows move slowly and an ask starts a process.
pub const FRESH_MS: u64 = 5 * 60 * 1_000;

impl Usage {
    /// Asks the program of each harness the caller may see that has one, when `always` (a
    /// `refresh`) or its figure wants it, and none is being asked.
    pub(super) fn ask_shown(&mut self, world: &mut World, from: Caller, always: bool) {
        for harness in Self::shown(world, from) {
            if self.wants_ask(world, &harness, always) {
                self.ask(world, &harness);
            }
        }
    }

    /// Whether the harness's program is asked now.
    fn wants_ask(&self, world: &World, harness: &HarnessId, always: bool) -> bool {
        if self
            .limits
            .get(harness)
            .is_none_or(|limits| limits.ask.is_none())
        {
            return false;
        }
        let entry = self.entry(harness);
        if entry.is_some_and(|entry| entry.asking) {
            return false;
        }
        if always {
            return true;
        }
        let wall = world.wall_millis();
        let old = |said: u64| wall.saturating_sub(said) >= FRESH_MS;
        let figure_wants = entry
            .is_none_or(|entry| entry.said.is_none_or(old) || past_reset(&entry.windows, wall));
        let asked_long_ago = entry
            .and_then(|entry| entry.asked)
            .is_none_or(|at| world.now().as_millis().saturating_sub(at.as_millis()) >= FRESH_MS);
        figure_wants && asked_long_ago
    }

    /// Runs the harness's program, its answer to come as a read's.
    fn ask(&mut self, world: &mut World, harness: &HarnessId) {
        let Some(ask) = self
            .limits
            .get(harness)
            .and_then(|limits| limits.ask.clone())
        else {
            return;
        };
        let now = world.now();
        let entry = self.entry_mut(harness);
        entry.asking = true;
        entry.asked = Some(now);
        let waiting = machine::Waiting::Usage(Waiting::Asked(harness.clone()));
        world.read(ReadCall::Ask(Box::new(ask)), waiting);
        world.log(Log::new(Level::Debug, "usage.asked").with("harness", harness.as_str()));
    }

    /// The program's answer: the windows its `result` speaks of are the figure from now on, kept,
    /// and every watcher is told the figure checked now; no answer leaves the board as it was.
    pub(super) fn answered_ask(&mut self, world: &mut World, harness: &HarnessId, reply: Reply) {
        self.entry_mut(harness).asking = false;
        let answer = match reply {
            Reply::Read(ReadAnswer::Asked(answer)) => answer,
            Reply::Rpc(_) | Reply::Store(_) | Reply::Read(_) | Reply::Git(_) => {
                Err(AskFailure::Ended)
            }
        };
        let result = match answer {
            Ok(Value::Object(result)) => result,
            Ok(_) => return Self::not_read(world, harness, "an answer that is not an object"),
            Err(failure) => return Self::not_read(world, harness, &failure.to_string()),
        };
        let Some(limits) = self.limits.get(harness) else {
            return;
        };
        let windows = limits.read(&result, world.wall_millis());
        if windows.is_empty() {
            return Self::not_read(world, harness, "an answer that names no window");
        }
        if self.take(world, harness, windows) {
            self.moved(world, harness);
        } else {
            self.tell(world, harness);
        }
    }

    /// A store's answer to a keep: only a refusal is said, in the log.
    pub(super) fn kept(world: &mut World, harness: &HarnessId, reply: &Reply) {
        if let Reply::Store(StoreAnswer::Failed(why)) = reply {
            let log = Log::new(Level::Warn, "usage.not_kept")
                .with("harness", harness.as_str())
                .with("error", why);
            world.log(log);
        }
    }

    /// Why an ask left the board as it was, in the log (S7: our words, never what it carried).
    fn not_read(world: &mut World, harness: &HarnessId, why: &str) {
        let log = Log::new(Level::Warn, "usage.ask_failed")
            .with("harness", harness.as_str())
            .with("error", why);
        world.log(log);
    }
}
