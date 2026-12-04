//! Access as one of the core's machines: the answers to what it asked (a manager's, the
//! store's record of a session), an ask's timeout, what the other machines raised (a session
//! made, a client that said `initialize`), and a client that left.

use localixd_contracts::access::{AccessAskResult, AskTarget, RefusalReason, normal};
use localixd_contracts::acp::Error;

use super::desk::Stage;
use super::{Access, Call, Due, HoldId, Reach, Waiting, refusal};
use crate::input::StoreAnswer;
use crate::io::{FolderRead, ReadAnswer};
use crate::machine::{self, Caller, HarnessCaller, Machine, Reply};
use crate::{ConnId, HarnessConn, World, sessions};

impl Machine for Access {
    type Call = Call;
    type Note = machine::Unfilled;
    type HarnessCall = machine::Unfilled;
    type HarnessNote = machine::Unfilled;
    type Waiting = Waiting;
    type Due = Due;

    fn call(&mut self, world: &mut World, from: Caller, call: Call) {
        Self::devices(world, from, call);
    }

    fn note(&mut self, _world: &mut World, _conn: ConnId, _note: Self::Note) {}

    fn harness_call(&mut self, _world: &mut World, _from: HarnessCaller, _call: Self::HarnessCall) {
    }

    fn harness_note(&mut self, _world: &mut World, _conn: HarnessConn, _note: Self::HarnessNote) {}

    fn answered(&mut self, world: &mut World, waiting: Waiting, reply: Reply) {
        match waiting {
            Waiting::Asked { hold, conn } => {
                let answer = match reply {
                    Reply::Rpc(Ok(value)) => serde_json::from_value::<AccessAskResult>(value)
                        .ok()
                        .map(|result| result.answer),
                    Reply::Rpc(Err(_)) | Reply::Store(_) | Reply::Read(_) | Reply::Git(_) => None,
                };
                if let Some(step) = self.heard(world, hold, conn, answer) {
                    Self::release(world, hold, step);
                }
            }
            Waiting::Real(hold) => {
                let Some(mut pending) = self.held.remove(&hold) else {
                    return;
                };
                let real = match reply {
                    Reply::Read(ReadAnswer::Folder(FolderRead::Real(real))) => Some(real),
                    Reply::Read(
                        ReadAnswer::Folder(FolderRead::Missing | FolderRead::NotAFolder)
                        | ReadAnswer::Print(_)
                        | ReadAnswer::Files(_)
                        | ReadAnswer::Machine(_)
                        | ReadAnswer::Harnesses(_)
                        | ReadAnswer::HarnessChanged(_)
                        | ReadAnswer::RegistryAgents(_)
                        | ReadAnswer::Asked(_),
                    )
                    | Reply::Rpc(_)
                    | Reply::Store(_)
                    | Reply::Git(_) => None,
                };
                if let Stage::Looking { target, reach, .. } = &mut pending.stage {
                    reach.read_as(*target, real);
                }
                let step = self.look(world, hold, pending);
                Self::release(world, hold, step);
            }
            Waiting::Devices(waiting) => Self::devices_failed(world, &waiting),
            Waiting::Looked(hold) => {
                let Some(pending) = self.held.remove(&hold) else {
                    return;
                };
                // A record the store does not have, or cannot read, is a session nobody knows:
                // nothing of a device's folders or harnesses to check it against.
                let record = match reply {
                    Reply::Store(StoreAnswer::Record(record)) => record,
                    Reply::Store(_) | Reply::Rpc(_) | Reply::Read(_) | Reply::Git(_) => None,
                };
                let place = record.map_or_else(AskTarget::default, |record| AskTarget {
                    folder: Some(normal(&record.cwd).unwrap_or(record.cwd)),
                    harness: Some(record.harness),
                });
                if let Stage::Looking {
                    reach:
                        Reach {
                            session: Some(id), ..
                        },
                    ..
                } = &pending.stage
                {
                    self.places.insert(id.clone(), place);
                }
                let step = self.look(world, hold, pending);
                Self::release(world, hold, step);
            }
        }
    }

    fn due(&mut self, world: &mut World, due: Due) {
        match due {
            Due::Ask(hold) => {
                let Some(mut pending) = self.held.remove(&hold) else {
                    return;
                };
                let capability = match &pending.stage {
                    Stage::Asking { needs, next, .. } => {
                        needs.get(*next).map(|need| need.capability)
                    }
                    Stage::Looking { .. } => None,
                };
                Self::end_round(world, hold, &mut pending, "timeout");
                let refused = refusal(RefusalReason::Timeout, capability);
                Self::release(world, hold, Some(Err(refused)));
            }
        }
    }

    fn event(&mut self, world: &mut World, event: &machine::Event) {
        if let machine::Event::Sessions(sessions::Event::Created {
            session,
            harness,
            cwd,
            ..
        }) = event
        {
            let place = AskTarget {
                folder: Some(normal(cwd).unwrap_or_else(|| cwd.clone())),
                harness: Some(harness.clone()),
            };
            self.places.insert(session.clone(), place);
        } else if let machine::Event::Peer(conn) = event {
            self.offer(world, *conn);
        }
    }

    fn closed(&mut self, world: &mut World, conn: ConnId) {
        self.allowed.remove(&conn);
        let gone: Vec<HoldId> = self
            .held
            .iter()
            .filter_map(|(hold, pending)| (pending.from.conn == conn).then_some(*hold))
            .collect();
        for hold in gone {
            if let Some(mut pending) = self.held.remove(&hold) {
                Self::end_round(world, hold, &mut pending, "gone");
                let cancelled = Error::new(-32800, "Request cancelled: cancelled");
                Self::release(world, hold, Some(Err(cancelled)));
            }
        }
    }
}
