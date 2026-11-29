//! One bounded run: its code, its output's head and its error output's tail; its input, its
//! environment and folder exactly as given; its deadline and its output's limit, each stopping
//! its group; and a program that is not there.

use std::time::{Duration, Instant};

use localixd_process::{Ended, Exit, Output, ProcessError, Program, Run, run};

use super::support::sh;

/// This process's blocked and ignored signals, as Linux says them: a stop that waited for the
/// SIGKILL after the grace usually means its children inherited SIGTERM blocked or ignored.
fn signal_masks() -> String {
    std::fs::read_to_string("/proc/self/status").map_or_else(
        |_| String::new(),
        |status| {
            status
                .lines()
                .filter(|line| line.starts_with("SigBlk:") || line.starts_with("SigIgn:"))
                .collect::<Vec<_>>()
                .join(", ")
        },
    )
}

async fn ran(run_: Run) -> Output {
    run(&run_).await.unwrap()
}

#[tokio::test]
async fn a_run_answers_its_code_its_output_and_its_error_output() {
    let output = ran(Run::new(sh("printf out; printf err >&2; exit 7")).errors(1024)).await;
    assert_eq!(output.ended, Ended::Exit(Exit::Code(7)));
    assert_eq!(
        (output.stdout.as_slice(), output.cut),
        (b"out".as_slice(), false)
    );
    assert_eq!(output.stderr, b"err");
    let unread = ran(Run::new(sh("printf err >&2"))).await;
    assert!(
        unread.stderr.is_empty(),
        "error output not asked for is not read"
    );
}

#[tokio::test]
async fn a_run_is_given_its_input_and_exactly_its_environment_and_folder() {
    let folder = tempfile::tempdir().unwrap();
    let real = folder.path().canonicalize().unwrap();
    let program = Program::new("/bin/sh")
        .args(["-c", "cat; echo; /usr/bin/env; /bin/pwd -P"])
        .env([("ONLY", "this")])
        .cwd(&real);
    let output = ran(Run::new(program).input(b"given".to_vec())).await;
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| {
            !line.starts_with("PWD=") && !line.starts_with("SHLVL=") && !line.starts_with("_=")
        })
        .collect();
    assert_eq!(lines, ["given", "ONLY=this", real.to_str().unwrap()]);
}

#[tokio::test]
async fn a_child_that_does_not_read_its_input_is_answered_by_its_exit() {
    let output = ran(Run::new(sh("exit 0")).input(vec![b'x'; 4 * 1024 * 1024])).await;
    assert_eq!(output.ended, Ended::Exit(Exit::Code(0)));
}

#[tokio::test]
async fn an_output_past_its_limit_is_cut_and_its_group_stopped() {
    let started = Instant::now();
    let output = ran(Run::new(sh("yes")).limit(1000)).await;
    assert!(output.cut && output.stdout.len() == 1000);
    assert!(output.stdout.chunks(2).all(|pair| pair == b"y\n"));
    assert!(
        matches!(output.ended, Ended::Exit(Exit::Signal(_))),
        "{:?}",
        output.ended
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "stopped, not run to the deadline; {}",
        signal_masks()
    );
}

#[tokio::test]
async fn the_error_output_keeps_its_last_bytes() {
    let script = "head -c 200000 /dev/zero | tr '\\0' a >&2; printf END >&2";
    let output = ran(Run::new(sh(script)).errors(100)).await;
    assert_eq!(output.stderr.len(), 100);
    assert!(output.stderr.ends_with(b"aaEND"));
}

#[tokio::test]
async fn a_run_past_its_deadline_is_stopped_with_its_group() {
    let started = Instant::now();
    let deadline = Duration::from_millis(200);
    let output = ran(Run::new(sh("sleep 300 & sleep 300 & wait")).deadline(deadline)).await;
    assert_eq!(output.ended, Ended::TimedOut);
    let took = started.elapsed();
    assert!(
        took >= deadline && took < Duration::from_secs(3),
        "{took:?}; {}",
        signal_masks()
    );
}

#[tokio::test]
async fn a_member_that_ignores_sigterm_is_killed_after_the_grace() {
    let (deadline, grace) = (Duration::from_millis(100), Duration::from_millis(300));
    let started = Instant::now();
    let run_ = Run::new(sh("trap '' TERM; sleep 300"))
        .deadline(deadline)
        .grace(grace);
    assert_eq!(ran(run_).await.ended, Ended::TimedOut);
    let took = started.elapsed();
    assert!(
        took >= deadline + grace && took < Duration::from_secs(3),
        "{took:?}"
    );
}

/// What the leader left may keep its output open however long; the deadline ends that wait,
/// the leader's own exit is the answer, and what it left is stopped.
#[tokio::test]
async fn what_a_finished_leader_left_holding_its_output_is_stopped_at_the_deadline() {
    let deadline = Duration::from_millis(300);
    let output = ran(Run::new(sh("sleep 300 & echo done")).deadline(deadline)).await;
    assert_eq!(output.ended, Ended::Exit(Exit::Code(0)));
    assert_eq!(output.stdout, b"done\n");
}

#[tokio::test]
async fn a_program_that_is_not_there_does_not_start() {
    let missing = run(&Run::new(Program::new("/nowhere/localixd-no-such-program"))).await;
    assert!(
        matches!(missing, Err(ProcessError::Start { .. })),
        "{missing:?}"
    );
}

#[tokio::test]
async fn a_counted_run_keeps_nothing_and_says_whether_its_output_passed_the_limit() {
    let within = ran(Run::new(sh("head -c 100000 /dev/zero"))
        .limit(200_000)
        .counted())
    .await;
    assert_eq!(within.ended, Ended::Exit(Exit::Code(0)));
    assert_eq!((within.stdout.len(), within.cut), (0, false));
    let past = ran(Run::new(sh("head -c 3000000 /dev/zero"))
        .limit(1000)
        .counted())
    .await;
    assert_eq!(
        (past.stdout.len(), past.cut),
        (0, true),
        "cut once past the limit, never kept"
    );
}
