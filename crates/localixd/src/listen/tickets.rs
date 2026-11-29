//! Short-lived, single-use tickets: a browser cannot set headers on a WebSocket, so it trades its
//! bearer token for a ticket (`POST /ticket`) and opens the socket with `?ticket=`. A ticket is
//! worth its device once, within 30 s; expired ones are dropped when the next is issued or used,
//! never on a timer (E5). Moments are milliseconds on the listener's own clock, given by the
//! caller.

use std::collections::VecDeque;

use localixd_contracts::ids::DeviceId;

/// How long a ticket may wait for its WebSocket.
pub(super) const TICKET_SECONDS: u64 = 30;
/// Outstanding tickets at most; past it the oldest go first (S6).
const MOST_TICKETS: usize = 1024;

/// The tickets issued and not used, oldest first.
#[derive(Debug, Default)]
pub(super) struct Tickets {
    open: VecDeque<(String, DeviceId, u64)>,
}

impl Tickets {
    fn sweep(&mut self, now: u64) {
        self.open.retain(|(_, _, expires)| *expires > now);
    }

    /// Issues `ticket` (the caller's random text) to `device` at `now`.
    pub(super) fn issue(&mut self, ticket: String, device: DeviceId, now: u64) {
        self.sweep(now);
        // Random tickets never repeat; one that did would stand for the newer issue alone.
        self.open.retain(|(each, _, _)| *each != ticket);
        while self.open.len() >= MOST_TICKETS {
            self.open.pop_front();
        }
        let expires = now.saturating_add(TICKET_SECONDS * 1000);
        self.open.push_back((ticket, device, expires));
    }

    /// The device `ticket` was issued to, once: used or expired, it is gone.
    pub(super) fn redeem(&mut self, ticket: &str, now: u64) -> Option<DeviceId> {
        let at = self.open.iter().position(|(each, _, _)| each == ticket);
        let found = at.and_then(|at| self.open.remove(at));
        self.sweep(now);
        found.and_then(|(_, device, expires)| (expires > now).then_some(device))
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::*;

    #[derive(Debug, Clone)]
    enum Op {
        Issue(u8, u8),
        Redeem(u8),
        Wait(u64),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            (0_u8..6, 0_u8..3).prop_map(|(ticket, device)| Op::Issue(ticket, device)),
            (0_u8..6).prop_map(Op::Redeem),
            (0_u64..40_000).prop_map(Op::Wait),
        ]
    }

    fn device(n: u8) -> DeviceId {
        DeviceId::try_from(format!("d{n}")).unwrap()
    }

    proptest! {
        /// Against a model, a map of ticket to device and expiry: a ticket redeems once, for its
        /// device, only before its 30 s are up.
        #[test]
        fn a_ticket_is_worth_its_device_once_within_its_time(
            ops in proptest::collection::vec(op(), 0..80)
        ) {
            let mut tickets = Tickets::default();
            let mut model: BTreeMap<String, (DeviceId, u64)> = BTreeMap::new();
            let mut now = 0_u64;
            for op in ops {
                match op {
                    Op::Issue(ticket, owner) => {
                        let ticket = format!("t{ticket}");
                        model.insert(ticket.clone(), (device(owner), now + 30_000));
                        tickets.issue(ticket, device(owner), now);
                    }
                    Op::Redeem(ticket) => {
                        let ticket = format!("t{ticket}");
                        let want = model
                            .remove(&ticket)
                            .and_then(|(owner, expires)| (expires > now).then_some(owner));
                        prop_assert_eq!(tickets.redeem(&ticket, now), want);
                    }
                    Op::Wait(ms) => now += ms,
                }
            }
        }
    }
}
