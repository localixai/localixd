//! Held sessions: sessions kept open in their harness after their last watcher left, least recently
//! used first, so a person moving between a few sessions finds each still open, its book in memory,
//! without the harness reading it again. A count per harness, never a timer (S6, E5): past
//! [`HELD_PER_HARNESS`] the least recently used that nothing needs is closed; the harness's own
//! idle stop still closes them all.

use localixd_contracts::ids::{HarnessId, SessionId};

use super::lru::Lru;

/// How many sessions nobody watches each harness keeps open.
pub(crate) const HELD_PER_HARNESS: usize = 8;

/// The sessions held, by when each was last opened or left.
#[derive(Debug, Clone, Default)]
pub(crate) struct Held {
    order: Lru<SessionId, HarnessId>,
}

impl Held {
    /// The session was opened or left just now: the last to be closed.
    pub(crate) fn used(&mut self, session: &SessionId, harness: &HarnessId) {
        self.order.put(session.clone(), harness.clone());
    }

    /// The session is no longer served (closed, deleted, its harness stopped).
    pub(crate) fn forget(&mut self, session: &SessionId) {
        self.order.remove(session);
    }

    /// The sessions of `harness` to close now: of those `unneeded` says nothing needs, the
    /// least recently used past the bound, oldest first. They are forgotten here.
    pub(crate) fn trim(
        &mut self,
        harness: &HarnessId,
        unneeded: impl Fn(&SessionId) -> bool,
    ) -> Vec<SessionId> {
        let idle: Vec<SessionId> = self
            .order
            .keys()
            .filter(|id| self.order.get(id) == Some(harness) && unneeded(id))
            .cloned()
            .collect();
        let over = idle.len().saturating_sub(HELD_PER_HARNESS);
        let closing: Vec<SessionId> = idle.into_iter().take(over).collect();
        for id in &closing {
            self.order.remove(id);
        }
        closing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: usize) -> SessionId {
        SessionId::new(format!("s-{n}"))
    }

    #[test]
    fn past_the_bound_the_least_recently_used_that_nothing_needs_is_closed() {
        let fake = HarnessId::try_from("fake".to_owned()).unwrap();
        let other = HarnessId::try_from("other".to_owned()).unwrap();
        let mut held = Held::default();
        for n in 0..10 {
            held.used(&id(n), &fake);
        }
        held.used(&id(99), &other);
        held.used(&id(0), &fake);
        // s-1 is watched again: it is needed, and the next oldest goes in its place.
        let closing = held.trim(&fake, |session| *session != id(1));
        assert_eq!(closing, vec![id(2)]);
        assert_eq!(held.trim(&other, |_| true), Vec::<SessionId>::new());
        assert_eq!(
            held.trim(&fake, |session| *session != id(1)),
            Vec::<SessionId>::new()
        );
    }
}
