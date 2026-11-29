//! Signals a child must die of. A disposition of "ignore" survives `exec` while a handler does
//! not: a daemon started with SIGTERM ignored (some CI runners and service wrappers start their
//! jobs so) would hand that on to every child, which would then outlive the SIGTERM a stop sends
//! and end only at the SIGKILL after the grace. For each of SIGTERM, SIGINT, SIGHUP and SIGQUIT
//! that this process was started ignoring, a handler is installed instead (it does nothing; a
//! caller listens for what it wants), so every child starts with the default action again. A
//! signal not ignored is left alone: Ctrl-C still ends a command. Linux says what is ignored in
//! `/proc/self/status`; elsewhere nothing can be read without `unsafe` (P5), so nothing changes.
//! (macOS runners and shells start jobs with these at their defaults.)

use std::sync::Once;

use tokio::signal::unix::{SignalKind, signal};

/// The signals a stop relies on, with their numbers on Linux.
const WATCHED: [(i32, fn() -> SignalKind); 4] = [
    (1, SignalKind::hangup),
    (2, SignalKind::interrupt),
    (3, SignalKind::quit),
    (15, SignalKind::terminate),
];

/// Done once a process: the handlers last as long as it does (tokio never removes one).
static ONCE: Once = Once::new();

/// Gives the process's children the default action for each stop signal it was started
/// ignoring. [`crate::run`] and [`crate::launch`] call it before every child, inside the tokio
/// runtime they need anyway; only the first call does anything.
pub(crate) fn children_get_default_signals() {
    ONCE.call_once(|| {
        let Some(ignored) = ignored_mask() else {
            return;
        };
        for (number, kind) in WATCHED {
            if is_set(ignored, number) {
                drop(signal(kind()));
            }
        }
    });
}

/// The `SigIgn` mask of this process, when the system says it.
fn ignored_mask() -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    parse_ignored(&status)
}

/// The `SigIgn:` line of a `/proc/<pid>/status` text, as its mask.
fn parse_ignored(status: &str) -> Option<u64> {
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("SigIgn:"))?;
    u64::from_str_radix(line.trim(), 16).ok()
}

/// Whether signal `number` is in `mask` (bit `number - 1`).
fn is_set(mask: u64, number: i32) -> bool {
    u32::try_from(number - 1)
        .ok()
        .and_then(|bit| 1_u64.checked_shl(bit))
        .is_some_and(|flag| mask & flag != 0)
}

#[cfg(test)]
mod tests {
    use super::{is_set, parse_ignored};

    #[test]
    fn the_ignored_mask_is_read_from_the_status_text() {
        let status = "Name:\tsh\nSigBlk:\t0000000000000000\nSigIgn:\t0000000000004002\n";
        let mask = parse_ignored(status).unwrap();
        assert!(is_set(mask, 15), "SIGTERM");
        assert!(is_set(mask, 2), "SIGINT");
        assert!(!is_set(mask, 1), "SIGHUP");
        assert!(!is_set(mask, 3), "SIGQUIT");
    }

    #[test]
    fn a_status_without_the_line_says_nothing() {
        assert_eq!(parse_ignored("Name:\tsh\n"), None);
        assert_eq!(parse_ignored("SigIgn:\tnot hex\n"), None);
    }

    #[test]
    fn a_number_out_of_range_is_not_set() {
        assert!(!is_set(u64::MAX, 0));
        assert!(!is_set(u64::MAX, 65));
    }
}
