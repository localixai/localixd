//! Calls pending while the owner is asked: when a device's grant says to ask about a capability,
//! its call waits while every other connected device whose grant allows `devices.manage` is asked
//! (`_ai.localix/access/ask`). The first answer wins and the others are withdrawn; a manager that
//! says `initialize` meanwhile is asked too; the asking device is never asked, even on another of
//! its connections. Past the timeout the call is refused, and so it is when nobody may answer.

use std::collections::BTreeMap;

use localixd_contracts::access::{
    AccessAnswer, AccessAskParams, AskedFor, Capability, Decision, DeviceGrant, RefusalReason,
};
use localixd_contracts::acp::Error;
use localixd_contracts::frame::AskId;
use localixd_contracts::ids::DeviceId;
use localixd_contracts::protocol::Target;

use super::gate::{Need, Reach, decision_for, refusal};
use super::{Access, Due, HoldId, Waiting};
use crate::machine::{self, Caller};
use crate::{ConnId, Level, Log, Peer, World};

/// The method a manager is asked on.
pub const ACCESS_ASK: &str = "_ai.localix/access/ask";

/// How many of one connection's calls may wait for the owner at once (S6): one more is refused,
/// so a client cannot fill the managers' screens or the daemon's memory with asks.
pub const HELD_PER_CONNECTION: usize = 64;

/// One call that waits.
#[derive(Debug)]
pub(super) struct Held {
    pub(super) from: Caller,
    pub(super) method: &'static str,
    pub(super) stage: Stage,
}

/// What a pending call waits for.
#[derive(Debug)]
pub(super) enum Stage {
    /// The store's record of the session it names, before its needs are known.
    Looking {
        capability: Capability,
        target: Target,
        reach: Reach,
    },
    /// Its needs are known; the `next` one is asked of the managers.
    Asking {
        needs: Vec<Need>,
        next: usize,
        offered: BTreeMap<ConnId, AskId>,
    },
}

/// How a pending call went on: through, refused, or still waiting.
pub(super) type Step = Option<Result<(), Error>>;

/// Whether `peer` may answer an ask of `asking`'s: it said `initialize` advertising the
/// extension (`_ai.localix/access/ask` is ours, and a plain client is not sent it), it is another
/// device, and its grant allows managing devices now, unasked.
fn manages(peer: &Peer, asking: &DeviceId) -> bool {
    let grant = peer.grant();
    peer.speaks_extension()
        && &grant.device != asking
        && grant.decisions.of(Capability::DevicesManage) == Decision::Allow
}

impl Access {
    /// Whether `conn` already has as many calls waiting as it may.
    pub(super) fn full(&self, conn: ConnId) -> bool {
        self.held
            .values()
            .filter(|pending| pending.from.conn == conn)
            .count()
            >= HELD_PER_CONNECTION
    }

    /// Takes a pending call's needs from `next` on: each allowed one passes, a refused one ends it,
    /// one to ask is put to the managers and the call waits (kept under `hold`).
    pub(super) fn advance(&mut self, world: &mut World, hold: HoldId, mut pending: Held) -> Step {
        let Stage::Asking {
            needs,
            next,
            offered,
        } = &mut pending.stage
        else {
            self.held.insert(hold, pending);
            return None;
        };
        let Some(peer) = world.peers().get(pending.from.conn) else {
            return Some(Err(refusal(RefusalReason::Revoked, None)));
        };
        let grant = peer.grant().clone();
        while let Some(need) = needs.get(*next) {
            let allowed = self
                .allowed
                .get(&pending.from.conn)
                .is_some_and(|set| set.contains(&need.capability));
            match decision_for(&grant, need, allowed) {
                Decision::Allow => *next += 1,
                Decision::Deny => {
                    world.log(
                        Log::new(Level::Info, "access.refused")
                            .with("device", &grant.device)
                            .with("method", pending.method)
                            .with("capability", need.capability.as_str()),
                    );
                    return Some(Err(refusal(
                        RefusalReason::NotGranted,
                        Some(need.capability),
                    )));
                }
                Decision::Ask => {
                    let params = ask_params(&grant, need, pending.method);
                    let managers: Vec<ConnId> = world
                        .peers()
                        .iter()
                        .filter_map(|(conn, peer)| manages(peer, &grant.device).then_some(conn))
                        .collect();
                    if managers.is_empty() {
                        return Some(Err(refusal(
                            RefusalReason::NobodyToAsk,
                            Some(need.capability),
                        )));
                    }
                    let Ok(params) = world.serialized(&params) else {
                        return Some(Err(Error::internal_error()));
                    };
                    for conn in managers {
                        let waiting = machine::Waiting::Access(Waiting::Asked { hold, conn });
                        let ask = world.ask_client(conn, ACCESS_ASK, params.clone(), waiting);
                        offered.insert(conn, ask);
                    }
                    world.arm(
                        world.now().after(self.ask_timeout),
                        machine::Due::Access(Due::Ask(hold)),
                    );
                    self.held.insert(hold, pending);
                    return None;
                }
            }
        }
        Some(Ok(()))
    }

    /// Puts the asks still open to `conn`, which has just said `initialize`, if it manages
    /// devices.
    pub(super) fn offer(&mut self, world: &mut World, conn: ConnId) {
        let Some(peer) = world.peers().get(conn).cloned() else {
            return;
        };
        for (hold, pending) in &mut self.held {
            let Stage::Asking {
                needs,
                next,
                offered,
            } = &mut pending.stage
            else {
                continue;
            };
            let (Some(need), Some(from)) = (needs.get(*next), world.peers().get(pending.from.conn))
            else {
                continue;
            };
            let asking = from.grant();
            if offered.contains_key(&conn) || !manages(&peer, &asking.device) {
                continue;
            }
            let params = ask_params(asking, need, pending.method);
            let Ok(params) = world.serialized(&params) else {
                continue;
            };
            let waiting = machine::Waiting::Access(Waiting::Asked { hold: *hold, conn });
            let ask = world.ask_client(conn, ACCESS_ASK, params, waiting);
            offered.insert(conn, ask);
        }
    }

    /// A manager's answer (or its failure) to the ask of `hold` it was sent: the first answer
    /// wins and ends the round; a failure only takes that manager's copy back, and the call
    /// keeps waiting for another.
    pub(super) fn heard(
        &mut self,
        world: &mut World,
        hold: HoldId,
        conn: ConnId,
        answer: Option<AccessAnswer>,
    ) -> Option<Step> {
        let mut pending = self.held.remove(&hold)?;
        let Stage::Asking {
            needs,
            next,
            offered,
        } = &mut pending.stage
        else {
            self.held.insert(hold, pending);
            return None;
        };
        offered.remove(&conn);
        let Some(answer) = answer else {
            self.held.insert(hold, pending);
            return None;
        };
        let capability = needs.get(*next).map(|need| need.capability)?;
        Self::end_round(world, hold, &mut pending, outcome_of(answer));
        let step = match answer {
            AccessAnswer::Deny => Some(Err(refusal(RefusalReason::Denied, Some(capability)))),
            AccessAnswer::Once | AccessAnswer::Session | AccessAnswer::Always => {
                if answer != AccessAnswer::Once {
                    // "Always" holds for the connection too; writing it into `access.toml` is
                    // the keeper's, which the shell does not run yet.
                    self.allowed
                        .entry(pending.from.conn)
                        .or_default()
                        .insert(capability);
                }
                if let Stage::Asking { next, .. } = &mut pending.stage {
                    *next += 1;
                }
                self.advance(world, hold, pending)
            }
        };
        Some(step)
    }

    /// Ends the round of `pending`: every copy still out is withdrawn, its timeout disarmed, and
    /// how it ended logged.
    pub(super) fn end_round(world: &mut World, hold: HoldId, pending: &mut Held, outcome: &str) {
        let Stage::Asking {
            needs,
            next,
            offered,
        } = &mut pending.stage
        else {
            return;
        };
        for (conn, ask) in std::mem::take(offered) {
            world.withdraw(conn, ask);
        }
        world.disarm(&machine::Due::Access(Due::Ask(hold)));
        let capability = needs.get(*next).map_or("", |need| need.capability.as_str());
        world.log(
            Log::new(Level::Info, "access.asked")
                .with("device", peer_device(world, pending.from.conn))
                .with("capability", capability)
                .with("outcome", outcome),
        );
    }
}

/// How an ask ended, as the log says it.
const fn outcome_of(answer: AccessAnswer) -> &'static str {
    match answer {
        AccessAnswer::Once => "once",
        AccessAnswer::Session => "session",
        AccessAnswer::Always => "always",
        AccessAnswer::Deny => "deny",
    }
}

/// What a manager is asked about one need of `asking`'s call.
fn ask_params(asking: &DeviceGrant, need: &Need, method: &str) -> AccessAskParams {
    AccessAskParams {
        device: AskedFor {
            id: asking.device.clone(),
            name: asking.name.clone(),
        },
        capability: need.capability,
        target: need.target.clone(),
        method: method.to_owned(),
        meta: None,
    }
}

fn peer_device(world: &World, conn: ConnId) -> DeviceId {
    world
        .peers()
        .get(conn)
        .map_or_else(DeviceId::local, |peer| peer.grant().device.clone())
}
