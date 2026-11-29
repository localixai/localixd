//! Nothing a child starts outlives it, nor what owns it: a group dropped, cancelled, panicked
//! with, or left in a runtime that shut down is killed whole, grandchildren included; a child
//! that ends on its own has what it left stopped; a stop is SIGTERM, then SIGKILL after the
//! grace. Each is shown by the end of a pipe every member holds (`support`).

use std::future::pending;
use std::time::{Duration, Instant};

use localixd_process::{Exit, Launch, Launched, launch};

use super::support::{GONE, closes_within, first_line, sh};

/// A child with two grandchildren that would sleep 300 s, all holding its output, said `up`.
async fn family() -> Launched {
    let mut launched = launch(&Launch::new(sh("sleep 300 & sleep 300 & echo up; wait")))
        .await
        .unwrap();
    assert_eq!(first_line(&mut launched.stdout).await, "up");
    launched
}

#[tokio::test]
async fn dropping_a_life_kills_its_whole_group_grandchildren_too() {
    let Launched {
        stdout,
        life,
        stdin,
    } = family().await;
    drop(life);
    assert!(
        closes_within(stdout, GONE).await,
        "a member outlived its group"
    );
    drop(stdin);
}

#[tokio::test]
async fn a_task_holding_a_life_that_is_aborted_leaves_no_child() {
    let Launched {
        stdout,
        life,
        stdin: _stdin,
    } = family().await;
    let task = tokio::spawn(life.run(pending()));
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(closes_within(stdout, GONE).await);
}

#[tokio::test]
async fn a_task_holding_a_life_that_panics_leaves_no_child() {
    let Launched {
        stdout,
        life,
        stdin: _stdin,
    } = family().await;
    let task = tokio::spawn(async move {
        let _held = life;
        panic!("the owner failed");
    });
    assert!(task.await.unwrap_err().is_panic());
    assert!(closes_within(stdout, GONE).await);
}

/// The daemon's runtime shut down (its `main` returned, a signal handled) with a harness still
/// running: the task that owned it is dropped, and with it the group.
#[test]
fn a_runtime_shut_down_with_a_child_running_leaves_none() {
    use std::os::fd::OwnedFd;
    let first = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let output: OwnedFd = first.block_on(async {
        let Launched {
            stdout,
            life,
            stdin,
        } = family().await;
        tokio::spawn(async move {
            let _input = stdin;
            life.run(pending()).await
        });
        tokio::task::yield_now().await;
        stdout.into_owned_fd().unwrap()
    });
    drop(first);
    let second = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    second.block_on(async {
        let pipe = tokio::net::unix::pipe::Receiver::from_owned_fd(output).unwrap();
        assert!(
            closes_within(pipe, GONE).await,
            "the runtime's children outlived it"
        );
    });
}

#[tokio::test]
async fn a_harness_that_ends_on_its_own_says_its_code_and_what_it_left_is_stopped() {
    let mut launched = launch(&Launch::new(sh(
        "sleep 300 & echo up; echo gone >&2; exit 3",
    )))
    .await
    .unwrap();
    assert_eq!(first_line(&mut launched.stdout).await, "up");
    let Launched {
        stdout,
        life,
        stdin: _stdin,
    } = launched;
    let finished = life.run(pending()).await.unwrap();
    assert_eq!((finished.exit, finished.stopped), (Exit::Code(3), false));
    assert_eq!(finished.stderr, "gone");
    assert!(
        closes_within(stdout, GONE).await,
        "what it left outlived it"
    );
}

#[tokio::test]
async fn a_stopped_harness_ends_with_its_group() {
    let Launched {
        stdout,
        life,
        stdin: _stdin,
    } = family().await;
    let finished = life.run(async {}).await.unwrap();
    assert!(finished.stopped);
    assert_eq!(finished.exit, Exit::Signal(15), "SIGTERM was enough");
    assert!(closes_within(stdout, GONE).await);
}

#[tokio::test]
async fn a_group_that_ignores_sigterm_is_killed_after_the_grace() {
    let grace = Duration::from_millis(300);
    let script = "trap '' TERM; sleep 300 & echo up; wait";
    let mut launched = launch(&Launch::new(sh(script)).grace(grace)).await.unwrap();
    assert_eq!(first_line(&mut launched.stdout).await, "up");
    let Launched {
        stdout,
        life,
        stdin: _stdin,
    } = launched;
    let started = Instant::now();
    let finished = life.run(async {}).await.unwrap();
    let took = started.elapsed();
    assert_eq!(finished.exit, Exit::Signal(9));
    assert!(took >= grace && took < grace * 10, "{took:?}");
    assert!(closes_within(stdout, GONE).await);
}

#[tokio::test]
async fn a_harness_speaks_over_its_stdin_and_stdout_and_ends_when_closed() {
    use tokio::io::AsyncWriteExt;
    let Launched {
        mut stdin,
        mut stdout,
        life,
    } = launch(&Launch::new(sh("exec cat"))).await.unwrap();
    let ended = tokio::spawn(life.run(pending()));
    stdin.write_all(b"{\"jsonrpc\":\"2.0\"}\n").await.unwrap();
    assert_eq!(first_line(&mut stdout).await, "{\"jsonrpc\":\"2.0\"}");
    drop(stdin);
    let finished = ended.await.unwrap().unwrap();
    assert_eq!((finished.exit, finished.stopped), (Exit::Code(0), false));
}

#[tokio::test]
async fn a_harness_stderr_tail_keeps_its_last_lines() {
    let script = "i=0; while [ $i -lt 50 ]; do i=$((i+1)); echo \"line $i\" >&2; echo >&2; done; printf 'no acp here' >&2; exit 2";
    let Launched { life, .. } = launch(&Launch::new(sh(script))).await.unwrap();
    let finished = life.run(pending()).await.unwrap();
    assert_eq!(finished.exit, Exit::Code(2));
    let lines: Vec<&str> = finished.stderr.lines().collect();
    assert_eq!(lines.len(), 40);
    assert_eq!((lines[0], lines[39]), ("line 12", "no acp here"));
}
