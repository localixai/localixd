//! What happens on a harness process's connection, routed: its requests and notifications to the
//! family that serves them, its answers to what waits for them, its end to the pool (what was
//! asked of it fails after the step, in `Core::on`). What an update or answer said in its own
//! `_meta` goes to usage, after the frame itself is routed.

use localixd_contracts::ids::HarnessId;
use localixd_contracts::wire::Meta;

use super::Core;
use crate::input::HarnessEvent;
use crate::machine::{HarnessCaller, Machine, Reply};
use crate::route::{HarnessCall, HarnessNote};
use crate::world::Dest;
use crate::{HarnessConn, Level, Log};

impl Core {
    /// Something on a harness process's connection, or its end.
    pub(super) fn harness(&mut self, conn: HarnessConn, event: HarnessEvent) {
        match event {
            HarnessEvent::Request { req, call } => match call {
                Ok(HarnessCall::Sessions(call)) => {
                    let from = HarnessCaller { conn, req };
                    self.sessions.harness_call(&mut self.world, from, call);
                }
                Err(error) => self.world.answer_harness(conn, req, Err(error)),
            },
            HarnessEvent::Notified { note, said } => {
                match note {
                    Ok(HarnessNote::Sessions(note)) => {
                        let said = said.as_deref();
                        self.sessions
                            .harness_update(&mut self.world, conn, note, said);
                    }
                    Ok(HarnessNote::Auth(note)) => {
                        self.auth.harness_note(&mut self.world, conn, note);
                    }
                    Err(error) => self.unparsed("harness", &error),
                }
                self.said(conn, said.as_deref());
            }
            HarnessEvent::Answered { ask, result, said } => {
                if self
                    .world
                    .asks
                    .get(&ask)
                    .is_some_and(|asked| asked.to == Dest::Harness(conn))
                {
                    self.reply(ask, Reply::Rpc(result));
                    self.said(conn, said.as_deref());
                }
            }
            HarnessEvent::Ignored | HarnessEvent::Closed => {}
            HarnessEvent::Ended(ended) => {
                let harness = self
                    .world
                    .pool
                    .harness_of(conn)
                    .map(HarnessId::as_str)
                    .map(str::to_owned);
                self.world.log(
                    Log::new(Level::Info, "harness.ended")
                        .with("harness", harness.unwrap_or_default())
                        .with(
                            "code",
                            ended.code.map_or_else(String::new, |code| code.to_string()),
                        )
                        .with("stopped", ended.stopped),
                );
                // What was asked of it fails in `on`, after this step.
                self.world.harness_ended(conn);
            }
        }
    }

    /// What a harness's update or answer said in its own `_meta`, to usage by its harness.
    fn said(&mut self, conn: HarnessConn, said: Option<&Meta>) {
        if let Some(meta) = said
            && let Some(harness) = self.world.pool.harness_of(conn).cloned()
        {
            self.usage.said(&mut self.world, &harness, meta);
        }
    }
}
