//! A process group an earlier run left behind (a daemon killed with SIGKILL cleans nothing up),
//! stopped as the daemon stops its own: SIGTERM to every member, SIGKILL to whatever is left
//! after the grace. Which groups are an earlier run's is the caller's to tell (it keeps their ids
//! and leaders' start times); this is only the safe signal calls (P5).

use std::time::Duration;

use crate::group::Group;

/// Stops the group `id`, which this process did not start: SIGTERM now, SIGKILL at the end of
/// `grace` to any member still there (zero: SIGKILL at once). With no leader of ours to wait
/// for, the grace is one deadline at a known moment (E5). Answers whether any member was there.
pub async fn stop_left_group(id: u32, grace: Duration) -> bool {
    let Some(mut group) = Group::left(id) else {
        return false;
    };
    if !group.alive() {
        return false;
    }
    group.stop(std::future::pending(), grace).await;
    true
}
