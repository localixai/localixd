//! The idle stop: a harness process that nothing holds (no request in flight to it, and no session
//! of it watched, turning, working beside a turn or asking) is stopped its idle time (the pool's
//! `idle_ms`, [`super::IDLE_MS`] unless `daemon.toml` says) after the moment the last hold ended.
//! After every step the core says which harnesses the sessions hold ([`World::settle_idle`]): one
//! held by nothing gets its one due moment, armed then and kept (it is not moved by later steps
//! that leave it idle), one held again is disarmed, and one a client warms (`warm.rs`) is armed
//! anew from that moment. No sweep and no period (E5): the moment is known when it is armed, and
//! when it comes the process is still idle, or it would have been disarmed.

use std::collections::BTreeSet;

use localixd_contracts::frame::AskId;
use localixd_contracts::ids::HarnessId;
use localixd_contracts::time::Now;

use super::{Due, Phase};
use crate::world::{Dest, World};
use crate::{HarnessConn, Level, Log, machine};

impl World {
    /// Arms the idle stop of each ready process nothing holds, and disarms it for one held again;
    /// `holds` says whether the sessions hold a harness.
    pub(crate) fn settle_idle(&mut self, holds: impl Fn(&HarnessId) -> bool) {
        if self.pool.running.is_empty() {
            return;
        }
        let asked: BTreeSet<HarnessConn> = self
            .asks
            .values()
            .filter_map(|asked| match asked.to {
                Dest::Harness(conn) => Some(conn),
                Dest::Client(_) | Dest::Store | Dest::Machine => None,
            })
            .collect();
        let at = Now::from_millis(self.now.as_millis().saturating_add(self.pool.idle_ms));
        let mut arm = Vec::new();
        let mut held = Vec::new();
        for (harness, running) in &self.pool.running {
            let ready = matches!(running.phase, Phase::Ready);
            let idle = ready && !asked.contains(&running.conn) && !holds(harness);
            let armed = self.pool.idle.contains(&running.conn);
            if idle && !armed {
                arm.push(running.conn);
            } else if !idle && armed {
                held.push(running.conn);
            }
        }
        for conn in arm {
            self.pool.idle.insert(conn);
            self.deadlines.arm(at, machine::Due::Pool(Due::Idle(conn)));
        }
        for conn in held {
            self.forget_idle(conn);
        }
    }

    /// Whether `harness`'s process has a request in flight besides `except`: a client's or a
    /// session's use of it.
    pub(crate) fn asked_besides(&self, harness: &HarnessId, except: Option<AskId>) -> bool {
        let Some(conn) = self.pool.running.get(harness).map(|running| running.conn) else {
            return false;
        };
        self.asks
            .iter()
            .any(|(ask, asked)| asked.to == Dest::Harness(conn) && Some(*ask) != except)
    }

    /// Disarms `conn`'s idle stop, if armed.
    pub(super) fn forget_idle(&mut self, conn: HarnessConn) {
        if self.pool.idle.remove(&conn) {
            self.deadlines.disarm(&machine::Due::Pool(Due::Idle(conn)));
        }
    }

    /// The idle stop of `conn` is due: the process still serving its harness is let go, its
    /// sessions opened again in a new one on the next use.
    pub(crate) fn idle_due(&mut self, conn: HarnessConn) {
        if !self.pool.idle.remove(&conn) {
            return;
        }
        let Some(harness) = self.pool.by_conn.get(&conn).cloned() else {
            return;
        };
        let serving =
            self.pool.running.get(&harness).is_some_and(|running| {
                running.conn == conn && matches!(running.phase, Phase::Ready)
            });
        if !serving {
            return;
        }
        self.log(Log::new(Level::Info, "harness.parked").with("harness", harness.as_str()));
        self.let_go(&harness, &super::end::gone());
    }
}
