//! A program written a moment ago starts, though other threads are starting processes as it is
//! written. On Linux a child forked by another thread holds a copy of the writer's descriptor
//! until its own exec closes it, and an exec of a file open for writing fails with ETXTBSY ("Text
//! file busy"); the adapter tries such a start again (`spawn.rs`). Seen in CI: a harness installed
//! and run at once while other tests ran processes. Linux only (`main.rs`): macOS never fails an
//! exec so.

use std::os::unix::fs::OpenOptionsExt as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use localixd_process::{Ended, Exit, Launch, Program, Run, launch, run};
use tokio::io::AsyncReadExt as _;

use crate::support::sh;

/// How many programs are written and started at once: enough to meet the window many times.
const WRITTEN: usize = 300;
/// How many tasks start processes all along.
const SPAWNERS: usize = 6;

/// `path` written whole with `text` and mode 0755, and closed, as an install writes a build.
fn write_program(path: &std::path::Path, text: &str) {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o755)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

/// Tasks that start a short process again and again until `done`.
fn spawners(done: &Arc<AtomicBool>) -> tokio::task::JoinSet<()> {
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..SPAWNERS {
        let done = Arc::clone(done);
        set.spawn(async move {
            while !done.load(Ordering::Relaxed) {
                run(&Run::new(sh("exit 0"))).await.unwrap();
            }
        });
    }
    set
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn a_program_just_written_runs_while_others_start() {
    let folder = tempfile::tempdir().unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let mut set = spawners(&done);
    for each in 0..WRITTEN {
        let path = folder.path().join(format!("agent-{each}"));
        write_program(&path, "#!/bin/sh\necho ran\n");
        let output = run(&Run::new(Program::new(&path)).deadline(Duration::from_secs(10))).await;
        let output = output.unwrap_or_else(|error| {
            panic!(
                "start {each} of {WRITTEN}: {error}: {:?}",
                std::error::Error::source(&error)
            )
        });
        assert_eq!(output.ended, Ended::Exit(Exit::Code(0)));
        assert_eq!(output.stdout, b"ran\n");
    }
    done.store(true, Ordering::Relaxed);
    while set.join_next().await.is_some() {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn a_harness_just_written_launches_while_others_start() {
    let folder = tempfile::tempdir().unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let mut set = spawners(&done);
    for each in 0..WRITTEN {
        let path = folder.path().join(format!("harness-{each}"));
        write_program(&path, "#!/bin/sh\necho up\n");
        let launched = launch(&Launch::new(Program::new(&path))).await;
        let mut launched = launched.unwrap_or_else(|error| {
            panic!(
                "launch {each} of {WRITTEN}: {error}: {:?}",
                std::error::Error::source(&error)
            )
        });
        let mut said = String::new();
        launched.stdout.read_to_string(&mut said).await.unwrap();
        assert_eq!(said, "up\n");
        let finished = launched.life.run(std::future::pending()).await.unwrap();
        assert_eq!(finished.exit, Exit::Code(0));
    }
    done.store(true, Ordering::Relaxed);
    while set.join_next().await.is_some() {}
}
