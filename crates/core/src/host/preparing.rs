//! Where the shell's warm-up stands (the registry fetched, a Node.js of the daemon's own, the
//! adapters of the agents on PATH installed): every step, whole, as the shell reports it. It is
//! told to every client that said `initialize` as `_ai.localix/harnesses/preparing`, and answered
//! within `_ai.localix/harnesses/list`, so a client that connects midway sees it too. A step that
//! names a harness the device may not use is left out of what that device sees. Once every step
//! has ended it is kept only while one failed, so a client can say why; the next warm-up's
//! report replaces it.

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessesPreparing, PreparingState};
use localixd_contracts::ext::notifications::{HarnessesPreparingNote, Notify};

use super::Host;
use crate::{ConnId, World};

impl Host {
    /// The shell's report of its warm-up: kept, and told to every client.
    pub(crate) fn preparing(&mut self, world: &mut World, preparing: HarnessesPreparing) {
        let failed = (preparing.steps.iter()).any(|step| step.state == PreparingState::Failed);
        let told: Vec<(ConnId, HarnessesPreparing)> = (world.peers().iter())
            .filter(|(_, peer)| peer.initialized())
            .map(|(conn, peer)| (conn, seen_by(&preparing, peer.grant())))
            .collect();
        self.preparing = (!preparing.done || failed).then_some(preparing);
        for (conn, params) in told {
            if let Ok(params) = world.serialized(&params) {
                world.notify(conn, HarnessesPreparingNote::NAME, params);
            }
        }
    }

    /// What `conn`'s device sees of the warm-up kept, for its list.
    pub(super) fn preparing_for(&self, world: &World, conn: ConnId) -> Option<HarnessesPreparing> {
        let preparing = self.preparing.as_ref()?;
        let peer = world.peers().get(conn)?;
        Some(seen_by(preparing, peer.grant()))
    }
}

/// `preparing` without the steps of harnesses `grant` does not let its device use.
fn seen_by(preparing: &HarnessesPreparing, grant: &DeviceGrant) -> HarnessesPreparing {
    let mine = |step: &&localixd_contracts::ext::harnesses::PreparingStep| {
        step.harness
            .as_ref()
            .is_none_or(|id| grant.harnesses.as_ref().is_none_or(|own| own.contains(id)))
    };
    HarnessesPreparing {
        steps: preparing.steps.iter().filter(mine).cloned().collect(),
        done: preparing.done,
    }
}
