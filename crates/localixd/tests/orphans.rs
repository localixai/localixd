//! Nothing a daemon killed with SIGKILL started outlives the next daemon's start on the same folder
//! (site/content/docs/harnesses.md "How a harness runs"): a harness that ignores its input, with a child in its
//! group, is left running by the killed daemon, and the next daemon stops that group. A group whose
//! id now belongs to an unrelated process (its leader started at another moment than the one
//! recorded) is left alone.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

use std::os::unix::process::CommandExt as _;
use std::process::Stdio;
use std::time::Duration;

use localixd_conformance::Home;
use serde_json::json;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, Command};

/// Far longer than any step takes (the reap is the 3 s grace): a failure is a missing line.
const WITHIN: Duration = Duration::from_secs(30);

/// Kills every group it names when the test ends, however it ends.
struct Reaper(Vec<u32>);

impl Drop for Reaper {
    fn drop(&mut self) {
        for group in &self.0 {
            let _gone = std::process::Command::new("kill")
                .args(["-KILL", "--", &format!("-{group}")])
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// Whether any member of the group `group` runs.
fn group_runs(group: u32) -> bool {
    // The same safe call the daemon probes a group with; a shell's `kill -0 -- -N` is not
    // portable (dash, Ubuntu's `sh`, refuses the `--`).
    let pid = i32::try_from(group)
        .ok()
        .and_then(rustix::process::Pid::from_raw);
    pid.is_some_and(|pid| rustix::process::test_kill_process_group(pid).is_ok())
}

/// `localixd acp --embedded` on `home`, its input held open, its log read.
fn daemon(
    home: &Home,
) -> (
    Child,
    tokio::io::Lines<BufReader<tokio::process::ChildStderr>>,
) {
    let mut daemon = Command::new(env!("CARGO_BIN_EXE_localixd"))
        .args(["acp", "--embedded"])
        .env("LOCALIXD_HOME", home.path())
        .env("LOCALIXD_LOG", "debug")
        .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let log = BufReader::new(daemon.stderr.take().unwrap()).lines();
    (daemon, log)
}

/// Reads the log until a line names `event`.
async fn logged(
    log: &mut tokio::io::Lines<BufReader<tokio::process::ChildStderr>>,
    event: &str,
) -> serde_json::Value {
    let named = format!("\"{event}\"");
    let seen = tokio::time::timeout(WITHIN, async {
        while let Some(line) = log.next_line().await.unwrap() {
            if line.contains(&named) {
                return serde_json::from_str(&line).unwrap();
            }
        }
        panic!("the daemon ended before it logged {event}");
    });
    seen.await.unwrap()
}

/// A dead daemon's file naming a group whose id is now an unrelated process's: the unrelated
/// process, and where the file is.
fn plant_unrelated(home: &Home, reaper: &mut Reaper) -> (std::process::Child, std::path::PathBuf) {
    let unrelated = std::process::Command::new("sleep")
        .arg("300")
        .process_group(0)
        .spawn()
        .unwrap();
    reaper.0.push(unrelated.id());
    let mut gone = std::process::Command::new("true").spawn().unwrap();
    let dead = gone.id();
    gone.wait().unwrap();
    let planted = home.path().join(format!("harness-groups/{dead}.json"));
    let long_ago = "Thu Jan 1 00:00:00 1970";
    let file = json!({ "daemon": { "pid": dead, "started": long_ago },
                       "groups": [{ "group": unrelated.id(), "started": long_ago }] });
    std::fs::write(&planted, file.to_string()).unwrap();
    (unrelated, planted)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_next_daemon_stops_what_a_killed_one_left_and_nothing_else() {
    let home = Home::new();
    let script = "sleep 300 & wait";
    let harnesses = format!(
        "default = \"orphan\"\n\n\
         [[harness]]\nid = \"orphan\"\nname = \"Orphan\"\nargv = [\"sh\", \"-c\", {}]\n",
        serde_json::to_string(&script).unwrap()
    );
    std::fs::write(home.path().join("harnesses.toml"), harnesses).unwrap();
    let mut reaper = Reaper(Vec::new());

    // The first daemon starts the harness for a session and keeps its group; then it is killed.
    let (mut first, mut log) = daemon(&home);
    let mut input = first.stdin.take().unwrap();
    let initialize = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "orphans", "version": "0" } } });
    let new = json!({ "jsonrpc": "2.0", "id": 2, "method": "session/new",
        "params": { "cwd": home.work(), "mcpServers": [] } });
    input
        .write_all(format!("{initialize}\n").as_bytes())
        .await
        .unwrap();
    // A session is asked for once `initialize` is answered, as a client does.
    let mut output = BufReader::new(first.stdout.take().unwrap()).lines();
    let answered = tokio::time::timeout(WITHIN, output.next_line()).await;
    assert!(answered.unwrap().unwrap().unwrap().contains("\"id\":1"));
    input
        .write_all(format!("{new}\n").as_bytes())
        .await
        .unwrap();
    // The group the daemon kept, as it logged it: its leader is the harness, which may not have
    // run a line of its own yet.
    let kept = logged(&mut log, "harness.group_kept").await;
    let group: u32 = kept["group"]
        .as_u64()
        .map(|group| u32::try_from(group).unwrap())
        .or_else(|| kept["group"].as_str().map(|group| group.parse().unwrap()))
        .unwrap_or_else(|| panic!("harness.group_kept names no group: {kept}"));
    reaper.0.push(group);
    let first_pid = first.id().unwrap();
    first.start_kill().unwrap();
    first.wait().await.unwrap();
    assert!(
        group_runs(group),
        "the harness outlived the daemon killed with SIGKILL"
    );

    let (mut unrelated, planted) = plant_unrelated(&home, &mut reaper);

    // The next daemon on the folder stops the harness's group, and only it.
    let (mut next, mut log) = daemon(&home);
    logged(&mut log, "harness.groups_reaped").await;
    assert!(!group_runs(group), "the group left was not stopped");
    assert!(
        group_runs(unrelated.id()),
        "an unrelated process was stopped"
    );
    assert!(
        !planted.exists(),
        "the dead daemon's file was not taken over"
    );
    let first_file = home.path().join(format!("harness-groups/{first_pid}.json"));
    assert!(
        !first_file.exists(),
        "the killed daemon's file was not taken over"
    );
    drop(next.stdin.take());
    tokio::time::timeout(WITHIN, next.wait())
        .await
        .unwrap()
        .unwrap();
    drop(input);
    unrelated.kill().unwrap();
    unrelated.wait().unwrap();
}
