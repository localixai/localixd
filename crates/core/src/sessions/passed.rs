//! What a client asks of one tool call or terminal of a session (ACP v2 `tool_call/cancel`,
//! `terminal/cancel`), passed to the session's harness under its own session id, and its answer
//! passed back as it came. The harness advertises which calls and terminals it can stop
//! (`capabilities.cancel` on each, passed on to the clients as it gave them) and answers `-32602`
//! for one unknown, ended or not cancellable (<https://agentclientprotocol.com/protocol/v2/draft/tool-calls>);
//! a v1 harness has neither method, and the translator answers `-32601` for it (D3). A session
//! not open in its harness runs no call or terminal: `-32602` here.

use localixd_contracts::acp::Error;
use localixd_contracts::ids::SessionId;
use serde_json::{Value, json};

use super::{Sessions, Wait, Waiting};
use crate::World;
use crate::machine::{self, Caller};

impl Sessions {
    /// `method`'s params, as the client sent them, go to the session's harness.
    pub(super) fn pass(
        &mut self,
        world: &mut World,
        from: Caller,
        (method, id): (&'static str, &SessionId),
        mut raw: Value,
    ) {
        let Some(live) = self.live.get_mut(id).filter(|live| live.open) else {
            let reason = "the session is not open in its harness: nothing of it runs";
            let error =
                Error::invalid_params().data(json!({ "sessionId": id.as_str(), "reason": reason }));
            return world.answer(from.conn, from.req, Err(error));
        };
        live.spoke_at = Some(world.now());
        raw["sessionId"] = live.harness_session.clone().into();
        let harness = live.harness.clone();
        let waiting = machine::Waiting::Sessions(Waiting(Wait::Passed { from }));
        if let Err(error) = world.ask_harness(&harness, method, raw, waiting) {
            world.answer(from.conn, from.req, Err(error));
        }
    }
}
