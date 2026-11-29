//! A child's process group: every child starts at the head of a group
//! of its own, so it is stopped with everything it started, however deep (S3, S6); and a group
//! still armed when its owner goes is killed then, so nothing outlives what owned it.

use std::future::Future;
use std::io;
use std::process::ExitStatus;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};
use tokio::process::Child;
use tokio::time::{Instant, timeout_at};

/// How long a group has between SIGTERM and SIGKILL.
pub const STOP_GRACE: Duration = Duration::from_secs(3);

/// A child's group, killed on drop while armed.
#[derive(Debug)]
pub(crate) struct Group {
    id: Pid,
    armed: bool,
}

impl Group {
    /// The group `child` leads (its id is the child's pid); none once the child was reaped.
    pub(crate) fn of(child: &Child) -> Option<Self> {
        let pid = i32::try_from(child.id()?).ok()?;
        Some(Self {
            id: Pid::from_raw(pid)?,
            armed: true,
        })
    }

    /// The group whose id is `id`, which this process did not start (one an earlier run left):
    /// never armed, as nothing here owns it.
    pub(crate) fn left(id: u32) -> Option<Self> {
        Some(Self {
            id: Pid::from_raw(i32::try_from(id).ok()?)?,
            armed: false,
        })
    }

    /// Whether `signal` reached any member; false once nothing is left (ESRCH).
    fn signal(&self, signal: Signal) -> bool {
        kill_process_group(self.id, signal).is_ok()
    }

    /// Whether any member is still there.
    pub(crate) fn alive(&self) -> bool {
        test_kill_process_group(self.id).is_ok()
    }

    /// Leaves the group as it is from now on: its leader ended and nothing must outlive less.
    pub(crate) fn disarm(&mut self) {
        self.armed = false;
    }

    /// Stops the group: SIGTERM to every member, then SIGKILL to whatever is left as soon as the
    /// leader has ended or the grace is over, whichever is first; with no grace, SIGKILL at once.
    /// Answers the leader's end when it came within the grace. Safe after the group ended.
    pub(crate) async fn stop(
        &mut self,
        leader: impl Future<Output = io::Result<ExitStatus>>,
        grace: Duration,
    ) -> Option<ExitStatus> {
        self.armed = false;
        if grace.is_zero() {
            self.signal(Signal::KILL);
            return None;
        }
        if !self.signal(Signal::TERM) {
            return None;
        }
        // One deadline at a known moment (E5): the end of the grace.
        let until = Instant::now()
            .checked_add(grace)
            .unwrap_or_else(Instant::now);
        let ended = timeout_at(until, leader).await.ok().and_then(Result::ok);
        // The leader has ended or the grace is over: whatever is left gets SIGKILL now. Members
        // had their SIGTERM with the leader, and one still there may only be dying; waiting on
        // would be a wait that no event ends (E5), the whole grace for a process gone a moment
        // later.
        if self.alive() {
            self.signal(Signal::KILL);
        }
        ended
    }
}

impl Drop for Group {
    /// The owner went without stopping it (dropped, cancelled, panicked, its runtime shut
    /// down): every member is killed now, as nothing can be awaited here.
    fn drop(&mut self) {
        if self.armed {
            self.signal(Signal::KILL);
        }
    }
}
