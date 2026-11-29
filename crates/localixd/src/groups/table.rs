//! The process table: each process's id, its group's, and when it started. A start time is what
//! tells a process from a later one that was given the same id, so a record of a group is its id
//! with its leader's start time. On Linux it is read from `/proc` (`super::proc`); elsewhere
//! (macOS) from `ps`, run through `localixd-process` (no `unsafe`, P5) with the locale and the
//! zone fixed, so a start time reads the same in every run.

use localixd_process::{Ended, Exit, Program, Run};

/// A process, or a group by its leader: its id, and when that process started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Record {
    /// The process's id (a group's is its leader's).
    pub(crate) id: u32,
    /// When it started: as `ps` says it on macOS (`Sat Nov 28 10:15:42 2026`, in UTC), the
    /// boot's id and the ticks since it on Linux (`6f1d…2a3b+912345`), compared whole.
    pub(crate) started: String,
}

/// One line of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) pid: u32,
    pub(super) group: u32,
    pub(super) started: String,
}

/// The processes `ps` listed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Table(Vec<Row>);

/// Every process of the machine; none when the table cannot be read.
pub(crate) async fn everything() -> Option<Table> {
    if cfg!(target_os = "linux") {
        return super::proc::everything().await;
    }
    listed(&["-A", "-o", "pid=,pgid=,lstart="]).await
}

/// The processes `pids` name, those still there.
pub(crate) async fn these(pids: &[u32]) -> Option<Table> {
    if cfg!(target_os = "linux") {
        return super::proc::these(pids).await;
    }
    let pids: Vec<String> = pids.iter().map(u32::to_string).collect();
    let pids = pids.join(",");
    listed(&["-o", "pid=,pgid=,lstart=", "-p", pids.as_str()]).await
}

async fn listed(args: &[&str]) -> Option<Table> {
    let program = Program::new("/bin/ps")
        .args(args)
        .env([("LC_ALL", "C"), ("TZ", "UTC")]);
    let printed = localixd_process::run(&Run::new(program)).await.ok()?;
    match printed.ended {
        // `ps -p` of ids that are all gone ends 1 with nothing listed: an empty table.
        Ended::Exit(Exit::Code(0 | 1)) => Some(parse(&String::from_utf8_lossy(&printed.stdout))),
        Ended::Exit(Exit::Code(_) | Exit::Signal(_)) | Ended::TimedOut => None,
    }
}

/// The rows of `ps -o pid=,pgid=,lstart=`: two numbers, then the start time, its spaces made one
/// (macOS pads a day under 10). A line that is not one is skipped.
fn parse(text: &str) -> Table {
    let rows = text.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let pid = words.next()?.parse().ok()?;
        let group = words.next()?.parse().ok()?;
        let started = words.collect::<Vec<_>>().join(" ");
        (!started.is_empty()).then_some(Row {
            pid,
            group,
            started,
        })
    });
    Table(rows.collect())
}

impl Table {
    pub(super) fn of(rows: Vec<Row>) -> Self {
        Self(rows)
    }

    fn row(&self, pid: u32) -> Option<&Row> {
        self.0.iter().find(|row| row.pid == pid)
    }

    /// The process `pid` as a record, when it is listed.
    pub(crate) fn record(&self, pid: u32) -> Option<Record> {
        self.row(pid).map(|row| Record {
            id: row.pid,
            started: row.started.clone(),
        })
    }

    /// Whether the process `record` names is still running: its id listed with its start time.
    pub(crate) fn running(&self, record: &Record) -> bool {
        self.row(record.id)
            .is_some_and(|row| row.started == record.started)
    }

    /// Whether the group `record` names is still the one its leader started. Its leader there,
    /// still leading it, with the start time recorded: yes; its leader there with another start
    /// time, or leading no group of that id: no, the id was given to another process. No leader
    /// but members left: yes, as an id is never given out while a group of it is there (POSIX),
    /// so a group of the recorded id with no leader is what that leader left; nothing left: no.
    pub(crate) fn still_left(&self, record: &Record) -> bool {
        match self.row(record.id) {
            Some(leader) => leader.group == record.id && leader.started == record.started,
            None => self.0.iter().any(|row| row.group == record.id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRINTED: &str = "    1     1 Sat Nov  7 13:02:02 2026\n\
                           \x20 200   200 Sat Nov 28 10:00:00 2026    \n\
                           \x20 201   200 Sat Nov 28 10:00:01 2026\n\
                           \x20 301   300 Sat Nov 28 10:00:02 2026\n\
                           \x20 400   400 Sat Nov 28 11:00:00 2026\n\
                           \x20 500   1 Sat Nov 28 11:00:00 2026\n\
                           not a row\n";

    fn record(id: u32, started: &str) -> Record {
        Record {
            id,
            started: started.to_owned(),
        }
    }

    #[test]
    fn a_row_is_two_ids_and_a_start_time_with_its_spaces_made_one() {
        let table = parse(PRINTED);
        assert_eq!(table.0.len(), 6);
        assert_eq!(table.record(1), Some(record(1, "Sat Nov 7 13:02:02 2026")));
    }

    #[test]
    fn a_group_whose_leader_started_when_recorded_is_still_left() {
        let table = parse(PRINTED);
        assert!(table.still_left(&record(200, "Sat Nov 28 10:00:00 2026")));
    }

    #[test]
    fn an_id_given_to_another_process_is_not_the_group_left() {
        let table = parse(PRINTED);
        // The id leads a group again, started later: another process's.
        assert!(!table.still_left(&record(400, "Sat Nov 28 10:00:00 2026")));
        // The id is a process leading no group of its own.
        assert!(!table.still_left(&record(500, "Sat Nov 28 11:00:00 2026")));
    }

    #[test]
    fn members_left_without_their_leader_are_still_the_group_and_nothing_left_is_none() {
        let table = parse(PRINTED);
        assert!(table.still_left(&record(300, "Sat Nov 28 10:00:00 2026")));
        assert!(!table.still_left(&record(600, "Sat Nov 28 10:00:00 2026")));
    }

    #[test]
    fn a_process_runs_while_its_id_is_listed_with_its_start_time() {
        let table = parse(PRINTED);
        assert!(table.running(&record(201, "Sat Nov 28 10:00:01 2026")));
        assert!(!table.running(&record(201, "Sat Nov 28 09:00:00 2026")));
        assert!(!table.running(&record(202, "Sat Nov 28 10:00:01 2026")));
    }
}
