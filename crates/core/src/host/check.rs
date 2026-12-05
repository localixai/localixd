//! The checks of the harnesses against the machine: one at a time. A client's refresh checks with
//! the network (the registry fetched again); a change heard in an install folder checks the machine
//! alone. Whoever asks while one runs shares the next, made once it has ended, as the running one
//! may have read the machine before what it was asked for was there; that next check reaches the
//! network when any of its askers is a client. A check due starts at the step's end
//! (`Host::settle`), so the asks of one step share it too.

use localixd_contracts::ext::harnesses::HarnessesRefreshResult;

use super::manage::{Made, answer_made, forget_removed};
use super::{Host, Waiting, details, tell};
use crate::io::{ReadAnswer, ReadCall};
use crate::machine::{self, Caller, Reply};
use crate::{World, harnesses};

/// A check of the harnesses: the clients it answers, whether it fetches the registry, and the
/// changes made before it, whose callers it answers too.
#[derive(Debug, Default)]
pub(super) struct Check {
    callers: Vec<Caller>,
    network: bool,
    pub(super) made: Vec<Made>,
}

impl Host {
    /// A client asks for the harnesses checked again (`_ai.localix/harnesses/refresh`): it
    /// joins the check due, which reaches the network.
    pub(super) fn refresh(&mut self, from: Caller) {
        let check = self.next.get_or_insert_with(Check::default);
        check.callers.push(from);
        check.network = true;
    }

    /// Something changed where a harness is installed, or a harness did not start: the machine
    /// alone is checked again, by the check due (one already due takes it). Nothing while no
    /// install folder is followed (no client listens).
    pub(super) fn heard(&mut self) {
        if !self.places.is_empty() {
            self.next.get_or_insert_with(Check::default);
        }
    }

    /// The daemon started: the `PATH` folders kept to follow, and the machine checked by the
    /// check due, even with no client listening, so the first one finds the harnesses ready.
    pub(crate) fn started(&mut self, path: Vec<String>) {
        self.path = path
            .into_iter()
            .filter(|folder| folder.starts_with('/'))
            .collect();
        self.machine_check();
    }

    /// The machine alone checked by the check due (one already due takes it).
    pub(super) fn machine_check(&mut self) {
        self.next.get_or_insert_with(Check::default);
    }

    /// Starts what is due when nothing runs: a client's change first (`manage`), else the check
    /// due.
    pub(super) fn start_due(&mut self, world: &mut World) {
        if self.checking.is_some() || self.changing.is_some() || self.start_change(world) {
            return;
        }
        let Some(check) = self.next.take() else {
            return;
        };
        let network = check.network;
        self.checking = Some(check);
        world.read(
            ReadCall::Harnesses { network },
            machine::Waiting::Host(Waiting::Refresh),
        );
    }

    /// The check in flight ended: the pool takes what it found, every client is told what changed
    /// (first, before the refresh is answered), and its callers are answered. The next check starts
    /// at the step's end.
    pub(super) fn checked(&mut self, world: &mut World, reply: Reply) {
        let Check {
            callers,
            network,
            made,
        } = self.checking.take().unwrap_or_default();
        let found = match reply {
            Reply::Read(ReadAnswer::Harnesses(found)) => found,
            Reply::Rpc(_) | Reply::Read(_) | Reply::Store(_) | Reply::Git(_) => {
                Err("not the harnesses checked".to_owned())
            }
        };
        let changed = match found {
            Ok(found) => {
                let mut changed = world.pool.update(found);
                forget_removed(world, &made, &mut changed);
                world.log(
                    crate::Log::new(crate::Level::Info, "harnesses.refreshed")
                        .with("changed", changed.len())
                        .with("network", network),
                );
                world.emit(machine::Event::Pool(harnesses::Event::Checked));
                tell(world, &changed);
                answer_made(world, made, Ok(&changed));
                Ok(changed)
            }
            Err(why) => {
                world.log(
                    crate::Log::new(crate::Level::Warn, "harnesses.check").with("error", &why),
                );
                let error = localixd_contracts::acp::Error::internal_error().data(why);
                answer_made(world, made, Err(&error));
                Err(error)
            }
        };
        for from in callers {
            // Each caller is told the harnesses as its device may see them (S1).
            let answer = changed.clone().and_then(|changed| {
                world.serialized(&HarnessesRefreshResult {
                    harnesses: details(world, from.conn),
                    changed,
                    meta: None,
                })
            });
            world.answer(from.conn, from.req, answer);
        }
    }
}
