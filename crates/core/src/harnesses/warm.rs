//! The warm start: a client that shows a new chat asks `session/options` for it, and the
//! `session/new` that follows needs the harness's process. One that has none is started then, by
//! the pool's own start (`initialize`, no session), so the session finds it ready instead of
//! waiting out its start. Nothing waits for it: the options are answered as before, and a start
//! that fails fails as any start does (its end counted, the machine checked again). A warmed
//! process that never gets a session is stopped as idle like any other (`idle.rs`).

use localixd_contracts::ids::HarnessId;

use crate::world::World;
use crate::{Level, Log};

impl World {
    /// A client is about to start a session in `harness`: its process is started when none runs;
    /// one that runs keeps a whole idle time from now (its idle stop disarmed here, armed again
    /// from now once the step ends). A harness that cannot start now (missing, refused, cooling
    /// down, the daemon ending) is left as it is and said in the log.
    pub(crate) fn warm(&mut self, harness: &HarnessId) {
        if let Some(running) = self.pool.running.get(harness) {
            let conn = running.conn;
            self.forget_idle(conn);
            return;
        }
        let said = match self.started(harness) {
            Ok(_) => Log::new(Level::Info, "harness.warming"),
            Err(error) => {
                Log::new(Level::Info, "harness.not_warmed").with("code", i32::from(error.code))
            }
        };
        self.log(said.with("harness", harness.as_str()));
    }
}
