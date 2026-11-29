//! The timers the watch model (`watch_model.rs`) runs on.

/// The model's timers: `(at, armed, which)`, fired by due time, then by order of arming.
#[derive(Default)]
pub(super) struct Timers {
    armed: u64,
    list: Vec<(u64, u64, Timer)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Timer {
    Quiet,
    Most,
    Fire,
    Rearm,
}

impl Timers {
    pub(super) fn set(&mut self, at: u64, timer: Timer) {
        self.armed += 1;
        self.list.push((at, self.armed, timer));
    }
    pub(super) fn clear(&mut self, timer: Timer) {
        self.list.retain(|&(_, _, armed)| armed != timer);
    }
    pub(super) fn has(&self, timer: Timer) -> bool {
        self.list.iter().any(|&(_, _, armed)| armed == timer)
    }
    pub(super) fn next_by(&mut self, until: u64) -> Option<(u64, Timer)> {
        let (at, armed) = self
            .list
            .iter()
            .filter(|t| t.0 <= until)
            .map(|t| (t.0, t.1))
            .min()?;
        let index = self.list.iter().position(|t| t.0 == at && t.1 == armed)?;
        let (at, _, timer) = self.list.remove(index);
        Some((at, timer))
    }
}
