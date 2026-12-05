//! The harnesses a client changes: the registry's agents read for it (`harnesses/available`), and
//! one added (from the registry or by its command) or taken away (`harnesses/add`,
//! `harnesses/remove`). A change waits its turn among
//! the checks, one thing at a time, so the warm-up's steps and its own never mix; once the shell
//! made it, the check that follows reads the machine again, and its caller is answered with that
//! check's list. The core names a harness by id alone (D1).

use localixd_contracts::acp::Error;
use localixd_contracts::ext::manage::{HarnessesAddResult, HarnessesRemoveResult};
use localixd_contracts::ids::HarnessId;

use super::check::Check;
use super::{Host, Waiting, details};
use crate::World;
use crate::io::{ChangeFailure, HarnessChange, ReadAnswer, ReadCall};
use crate::machine::{self, Caller, Reply};

/// A change the shell made, waiting for the check that follows it.
#[derive(Debug)]
pub(super) struct Made {
    from: Caller,
    change: HarnessChange,
    notes: Vec<String>,
}

impl Host {
    /// A client asks for the registry's agents: read now, beside any check.
    pub(super) fn available(world: &mut World, from: Caller) {
        world.read(
            ReadCall::RegistryAgents,
            machine::Waiting::Host(Waiting::Available(from)),
        );
    }

    /// A client asks for a change: it waits its turn among the checks.
    pub(super) fn ask_change(&mut self, from: Caller, change: HarnessChange) {
        self.changes.push_back((from, change));
    }

    /// Starts the change due, when nothing runs; whether one started.
    pub(super) fn start_change(&mut self, world: &mut World) -> bool {
        let Some((from, change)) = self.changes.pop_front() else {
            return false;
        };
        world.read(
            ReadCall::HarnessChange(change.clone()),
            machine::Waiting::Host(Waiting::Change),
        );
        self.changing = Some((from, change));
        true
    }

    /// The shell made the change, or did not: one made waits for the check due, which every
    /// change joins; one refused or failed is answered now.
    pub(super) fn changed(&mut self, world: &mut World, reply: Reply) {
        let Some((from, change)) = self.changing.take() else {
            return;
        };
        let made = match reply {
            Reply::Read(ReadAnswer::HarnessChanged(made)) => made,
            Reply::Rpc(_) | Reply::Read(_) | Reply::Store(_) | Reply::Git(_) => Err(
                ChangeFailure::Failed("not the change of the harnesses".to_owned()),
            ),
        };
        match made {
            Ok(notes) => {
                let check = self.next.get_or_insert_with(Check::default);
                check.made.push(Made {
                    from,
                    change,
                    notes,
                });
            }
            Err(failure) => world.answer(from.conn, from.req, Err(refusal(failure))),
        }
    }
}

/// Each harness a change made before the check took away, forgotten when the check no longer
/// finds it and none of its processes runs; added to `changed` when it was not there.
pub(super) fn forget_removed(world: &mut World, made: &[Made], changed: &mut Vec<HarnessId>) {
    for each in made {
        if let HarnessChange::Remove { id } = &each.change
            && world.pool.forget(id)
            && !changed.contains(id)
        {
            changed.push(id.clone());
        }
    }
}

/// The answer to `harnesses/available`, as the shell read it.
pub(super) fn listed(world: &mut World, from: Caller, reply: Reply) {
    let answer = match reply {
        Reply::Read(ReadAnswer::RegistryAgents(Ok(agents))) => {
            let result =
                localixd_contracts::ext::manage::HarnessesAvailableResult { agents, meta: None };
            world.serialized(&result)
        }
        Reply::Read(ReadAnswer::RegistryAgents(Err(why))) => Err(Error::internal_error().data(why)),
        Reply::Rpc(_) | Reply::Read(_) | Reply::Store(_) | Reply::Git(_) => {
            Err(Error::internal_error().data("not the registry's agents"))
        }
    };
    world.answer(from.conn, from.req, answer);
}

/// Each change the check after it waited for, answered with that check's list: `changed` from
/// the check, or why it could not be made (`Err`).
pub(super) fn answer_made(
    world: &mut World,
    made: Vec<Made>,
    checked: Result<&[HarnessId], &Error>,
) {
    for Made {
        from,
        change,
        notes,
    } in made
    {
        let answer = match checked {
            Err(error) => Err(error.clone()),
            Ok(changed) => {
                let harnesses = details(world, from.conn);
                let changed = changed.to_vec();
                match change {
                    HarnessChange::Add { .. } | HarnessChange::Define { .. } => {
                        world.serialized(&HarnessesAddResult {
                            harnesses,
                            changed,
                            notes,
                            meta: None,
                        })
                    }
                    HarnessChange::Remove { .. } => world.serialized(&HarnessesRemoveResult {
                        harnesses,
                        changed,
                        meta: None,
                    }),
                }
            }
        };
        world.answer(from.conn, from.req, answer);
    }
}

/// A change not made, as a client reads it: asked wrong (`-32602`), or failed (`-32603`).
fn refusal(failure: ChangeFailure) -> Error {
    match failure {
        ChangeFailure::Refused(why) => Error::invalid_params().data(why),
        ChangeFailure::Failed(why) => Error::internal_error().data(why),
    }
}
