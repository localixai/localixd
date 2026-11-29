//! The process table on Linux, read from `/proc` rather than from `ps`'s words: each process's
//! group and start from `/proc/<pid>/stat`, its start the clock ticks since boot (field 22), with
//! the boot's id (`/proc/sys/kernel/random/boot_id`) so a start of one boot is never taken for
//! the same tick of another. Only equality is asked of a start, and both are kept as read: no
//! arithmetic with the wall clock (`btime`), which a clock adjustment moves, so a live daemon's
//! file never looks stale.

use std::path::Path;

use super::table::{Row, Table};

/// Every process of the machine; none when `/proc` cannot be read.
pub(super) async fn everything() -> Option<Table> {
    read(|| {
        let pids = std::fs::read_dir("/proc").ok()?.filter_map(|entry| {
            let name = entry.ok()?.file_name();
            name.to_str()?.parse::<u32>().ok()
        });
        Some(pids.collect())
    })
    .await
}

/// The processes `pids` name, those still there.
pub(super) async fn these(pids: &[u32]) -> Option<Table> {
    let pids = pids.to_vec();
    read(move || Some(pids)).await
}

/// The rows of the processes `pids` gives, off the async threads; a process gone between the
/// listing and its read is not there.
async fn read(pids: impl FnOnce() -> Option<Vec<u32>> + Send + 'static) -> Option<Table> {
    tokio::task::spawn_blocking(move || {
        let boot = booted(&std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?)?;
        let rows = pids()?.into_iter().filter_map(|pid| {
            let stat =
                std::fs::read_to_string(Path::new("/proc").join(pid.to_string()).join("stat"));
            row(&stat.ok()?, &boot)
        });
        Some(Table::of(rows.collect()))
    })
    .await
    .ok()
    .flatten()
}

/// This boot's id, as `/proc/sys/kernel/random/boot_id` holds it (one line, a UUID).
pub(super) fn booted(id: &str) -> Option<String> {
    let id = id.trim();
    let uuid = id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    uuid.then(|| id.to_owned())
}

/// One process's row from its `/proc/<pid>/stat`. The name (field 2) is in parentheses and may
/// hold spaces and parentheses itself, so the fields are read after its last `)`: the state
/// (3), the parent (4), the group (5) … the start (22).
pub(super) fn row(stat: &str, boot: &str) -> Option<Row> {
    let (pid, rest) = stat.split_once(" (")?;
    let (_, fields) = rest.rsplit_once(") ")?;
    let fields: Vec<&str> = fields.split_whitespace().collect();
    let group = fields.get(2)?.parse().ok()?;
    let ticks: u64 = fields.get(19)?.parse().ok()?;
    Some(Row {
        pid: pid.trim().parse().ok()?,
        group,
        started: format!("{boot}+{ticks}"),
    })
}

#[cfg(test)]
mod tests {
    use super::{booted, row};
    use crate::groups::table::{Record, Table};

    /// `boot_id` and a `/proc/<pid>/stat` as Linux 6.8 prints them (Ubuntu 24.04), the name
    /// holding a space and a parenthesis.
    const BOOT: &str = "6f1d2c3b-4a5e-4f60-9b7a-8c9d0e1f2a3b\n";
    const OTHER_BOOT: &str = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d";
    const PROCESS: &str = "4242 (my (agent) x) S 4100 4242 4100 34816 4242 4194560 1015 0 0 \
                           0 3 1 0 0 20 0 7 0 912345 1263661056 3122 18446744073709551615 1 1 0 \
                           0 0 0 0 4096 134234626 0 0 0 17 2 0 0 0 0 0\n";

    #[test]
    fn the_boot_is_the_id_the_kernel_gave_it() {
        assert_eq!(
            booted(BOOT).as_deref(),
            Some("6f1d2c3b-4a5e-4f60-9b7a-8c9d0e1f2a3b")
        );
        assert_eq!(booted(""), None);
        assert_eq!(booted("btime 1764320400\n"), None);
    }

    #[test]
    fn a_row_is_the_pid_the_group_and_the_start_in_ticks_of_this_boot() {
        let boot = booted(BOOT).unwrap();
        let row = row(PROCESS, &boot).unwrap();
        assert_eq!((row.pid, row.group), (4242, 4242));
        assert_eq!(row.started, "6f1d2c3b-4a5e-4f60-9b7a-8c9d0e1f2a3b+912345");
    }

    #[test]
    fn a_group_is_left_only_with_its_boot_and_its_ticks_both_the_same() {
        let boot = booted(BOOT).unwrap();
        let now = Table::of(vec![row(PROCESS, &boot).unwrap()]);
        let recorded = |boot: &str, ticks: u64| Record {
            id: 4242,
            started: format!("{boot}+{ticks}"),
        };
        assert!(now.still_left(&recorded(&boot, 912_345)));
        assert!(now.running(&recorded(&boot, 912_345)));
        // The same tick of another boot, or another tick of this one: another process.
        assert!(!now.still_left(&recorded(OTHER_BOOT, 912_345)));
        assert!(!now.still_left(&recorded(&boot, 912_346)));
        assert!(!now.running(&recorded(OTHER_BOOT, 912_345)));
    }

    #[test]
    fn a_stat_cut_short_is_no_row() {
        assert!(row("4242 (sh) S 4100", "b").is_none());
        assert!(row("not a stat", "b").is_none());
    }
}
