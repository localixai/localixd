//! A harness's form or link tied to a request rather than a session (ACP v2 `elicitation/create`
//! with `requestId`, "Request-scoped elicitation, tied to a specific JSON-RPC request outside of a
//! session (e.g., during auth/configuration phases before any session is started)"): a harness
//! signing a person in through `auth/login` asks the client that called it for a link to open or
//! a code to type. The request it names must be one the daemon sent this very harness for one
//! client and still waits on (`machine::Waiting::for_client`); the question goes to that client
//! alone, its `requestId` the client's own id of its call, when the client said it takes the mode
//! and its device still may make the call (S1). Its answer goes back to the harness as it came;
//! a client that leaves, fails the question or is gone is answered `cancel`. When a link's flow
//! completes, the harness's `elicitation/complete` goes to that client. Anything else is
//! `-32602`, the answer for a question tied to nothing the daemon serves.
//!
//! On the wire each side numbers its own requests: the harness's `requestId` is its id of the
//! daemon's request and the client's is the client's id of its call. The `acp` adapter, which
//! alone sees those ids, turns the first into the core's number for the request (an [`AskId`]'s,
//! a string when it names none the daemon has in flight) and the core's number for the client's
//! call ([`ReqId`](localixd_contracts::frame::ReqId)'s) back into the client's id.

use std::collections::{BTreeMap, VecDeque};

use localixd_contracts::access::{AskTarget, Capability, Decision};
use localixd_contracts::acp::Error;
use localixd_contracts::frame::AskId;
use localixd_contracts::ids::HarnessId;
use serde_json::{Value, json};

use super::asks::Kind;
use super::{Sessions, Wait, Waiting};
use crate::access::{Need, decision_for};
use crate::machine::{self, HarnessCaller};
use crate::world::Dest;
use crate::{ConnId, HarnessConn, World};

/// How many tied questions may be open at once (S6): one more is refused.
pub(super) const OPEN: usize = 64;

/// How many tied links whose completion may still come are remembered (S6).
pub(super) const LINKS: usize = 64;

/// One tied question put to its client.
#[derive(Debug, Clone)]
struct Open {
    /// The harness's question, answered once.
    from: HarnessCaller,
    /// The harness that asked.
    harness: HarnessId,
    /// The client it was put to, and the core's number for it there.
    conn: ConnId,
    ask: AskId,
    kind: Kind,
}

/// The tied questions open and the links that may still complete.
#[derive(Debug, Clone, Default)]
pub(super) struct Tied {
    open: BTreeMap<u64, Open>,
    next: u64,
    /// Each link put to a client by its `elicitationId`, with the harness process that asked it
    /// and the client, oldest first.
    links: VecDeque<(String, HarnessConn, ConnId)>,
}

impl Sessions {
    /// A harness's question tied to a request: put to the client the request was made for, or
    /// refused.
    pub(super) fn tied(
        &mut self,
        world: &mut World,
        from: HarnessCaller,
        kind: Kind,
        params: Value,
    ) {
        match self.put_tied(world, from, kind, params) {
            Ok(()) => {}
            Err(reason) => {
                let error = Error::invalid_params().data(json!({ "reason": reason }));
                world.answer_harness(from.conn, from.req, Err(error));
            }
        }
    }

    fn put_tied(
        &mut self,
        world: &mut World,
        from: HarnessCaller,
        kind: Kind,
        mut params: Value,
    ) -> Result<(), &'static str> {
        let unknown = "a question tied to a request the daemon has not sent this harness, or sent for no one client";
        let ask = params["requestId"]
            .as_u64()
            .map(AskId::new)
            .ok_or(unknown)?;
        let asked = world.asks.get(&ask).ok_or(unknown)?;
        if asked.to != Dest::Harness(from.conn) {
            return Err(unknown);
        }
        let (caller, capability) = asked.waiting.for_client().ok_or(unknown)?;
        let harness = world.pool().harness_of(from.conn).cloned().ok_or(unknown)?;
        if !takes(world, caller.conn, &kind, capability, &harness) {
            return Err("the client the request was made for does not take this question");
        }
        if self.asks.tied.open.len() >= OPEN {
            return Err("too many questions tied to requests are open");
        }
        params["requestId"] = caller.req.get().into();
        let link = (kind == Kind::Url)
            .then(|| params["elicitationId"].as_str().map(ToOwned::to_owned))
            .flatten();
        self.asks.tied.next += 1;
        let number = self.asks.tied.next;
        let waiting = machine::Waiting::Sessions(Waiting(Wait::Tied { number }));
        let ask = world.ask_client(caller.conn, kind.method(), params, waiting);
        let tied = &mut self.asks.tied;
        if let Some(link) = link {
            if tied.links.len() == LINKS {
                tied.links.pop_front();
            }
            tied.links.push_back((link, from.conn, caller.conn));
        }
        let open = Open {
            from,
            harness,
            conn: caller.conn,
            ask,
            kind,
        };
        tied.open.insert(number, open);
        Ok(())
    }

    /// The client answered a tied question: the harness gets the answer as it came, or `cancel`
    /// when the client failed it or is gone.
    pub(super) fn tied_answered(
        &mut self,
        world: &mut World,
        number: u64,
        result: Result<Value, Error>,
    ) {
        let Some(open) = self.asks.tied.open.remove(&number) else {
            return;
        };
        let answer = result.unwrap_or_else(|_failed| open.kind.cancelled());
        world.answer_harness(open.from.conn, open.from.req, Ok(answer));
    }

    /// A link's flow completed: told to the client it was put to when this harness asked it;
    /// whether it was a tied link.
    pub(super) fn tied_completed(
        &mut self,
        world: &mut World,
        conn: HarnessConn,
        link: &str,
    ) -> bool {
        let links = &mut self.asks.tied.links;
        let Some(at) = links
            .iter()
            .position(|(id, by, _)| id == link && *by == conn)
        else {
            return false;
        };
        if let Some((_, _, client)) = links.remove(at) {
            world.notify(
                client,
                "elicitation/complete",
                json!({ "elicitationId": link }),
            );
        }
        true
    }

    /// `harness`'s process ended: its tied questions are taken back from their clients (there
    /// is nobody to answer).
    pub(super) fn tied_ended(&mut self, world: &mut World, harness: &HarnessId) {
        let tied = &mut self.asks.tied;
        let gone: Vec<u64> = (tied.open.iter())
            .filter(|(_, open)| open.harness == *harness)
            .map(|(number, _)| *number)
            .collect();
        for number in gone {
            if let Some(open) = tied.open.remove(&number) {
                world.withdraw(open.conn, open.ask);
            }
        }
    }
}

/// Whether the client of `conn` takes a question of `kind` and its device may still make the
/// call it is tied to (`capability` on `harness`, S1).
fn takes(
    world: &World,
    conn: ConnId,
    kind: &Kind,
    capability: Capability,
    harness: &HarnessId,
) -> bool {
    let need = Need {
        capability,
        target: AskTarget {
            folder: None,
            harness: Some(harness.clone()),
        },
    };
    world.peers().get(conn).is_some_and(|peer| {
        peer.initialized()
            && kind.taken_by(peer.takes())
            && decision_for(peer.grant(), &need, false) != Decision::Deny
    })
}
