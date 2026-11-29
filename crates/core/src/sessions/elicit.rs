//! A harness's forms and links (ACP v2 `elicitation/create`, `elicitation/complete`): a question
//! tied to one of its sessions is put to that session's watchers like a permission (`asks.rs`), to
//! those whose client said it takes the mode. The daemon offers every harness both modes at its
//! `initialize`, so a harness may ask either; any other mode is `-32602`, as ACP answers a mode
//! not advertised. A question tied to a request rather than a session (`requestId`) is `-32602`
//! too: the daemon puts a harness's questions to a session's watchers, and none watches a request.
//! When a link's flow completes the harness says `elicitation/complete`, and every watcher of its
//! session that takes links hears it; the daemon remembers the newest [`LINKS`] links for that.
//! <https://agentclientprotocol.com/protocol/v2/draft/elicitation>

use localixd_contracts::acp::Error;
use serde_json::{Value, json};

use super::Sessions;
use super::asks::Kind;
use crate::machine::HarnessCaller;
use crate::{ConnId, HarnessConn, World};

/// How many links whose completion may still come are remembered (S6): the oldest is forgotten,
/// and its completion, should it come, reaches nobody.
pub(super) const LINKS: usize = 256;

/// The notification a link's completion is told with.
const COMPLETE: &str = "elicitation/complete";

impl Sessions {
    /// A harness asks a form or a link of a person.
    pub(super) fn elicitation(&mut self, world: &mut World, from: HarnessCaller, params: Value) {
        if params.get("sessionId").is_none() {
            let reason = "a question tied to a request is not taken: the daemon puts a harness's questions to the watchers of one of its sessions";
            return refuse(world, from, reason);
        }
        let kind = match params["mode"].as_str() {
            Some("form") => Kind::Form,
            Some("url") => Kind::Url,
            _ => return refuse(world, from, "a mode the daemon does not take: form and url"),
        };
        if kind == Kind::Url
            && let (Some(link), Some(id)) = (
                params["elicitationId"].as_str(),
                self.asked_of(world, from, &params),
            )
        {
            if self.asks.links.len() == LINKS {
                self.asks.links.pop_front();
            }
            self.asks.links.push_back((link.to_owned(), id));
        }
        self.ask(world, from, kind, params);
    }

    /// A link's flow completed: every watcher of its session that takes links hears it.
    pub(super) fn completed(&mut self, world: &mut World, conn: HarnessConn, params: &Value) {
        let Some(link) = params["elicitationId"].as_str() else {
            return;
        };
        let Some(at) = self.asks.links.iter().position(|(id, _)| id == link) else {
            return;
        };
        let Some((_, session)) = self.asks.links.remove(at) else {
            return;
        };
        let Some(live) = self.live.get(&session) else {
            return;
        };
        // Only the harness that asked completes its own link.
        if world.pool().harness_of(conn) != Some(&live.harness) {
            return;
        }
        let watchers: Vec<ConnId> = live.peers.iter().copied().collect();
        for watcher in watchers {
            let takes = world
                .peers()
                .get(watcher)
                .is_some_and(|peer| peer.takes().url);
            if takes {
                world.notify(watcher, COMPLETE, json!({ "elicitationId": link }));
            }
        }
    }
}

/// `-32602` saying why the question is not put to anyone.
fn refuse(world: &mut World, from: HarnessCaller, reason: &str) {
    let error = Error::invalid_params().data(json!({ "reason": reason }));
    world.answer_harness(from.conn, from.req, Err(error));
}
