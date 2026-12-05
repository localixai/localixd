//! The conformance suite (AGENTS.md V3): every case runs the daemon with the test kit's fake
//! agent as its harness and compares its whole conversation with the case's recorded trace
//! (`conformance/traces/<case>.jsonl`, recorded from the Bun daemon: the contract). A run that
//! differs is fixed in the daemon or the fake agent; `LOCALIXD_CONFORMANCE_RECORD=1` rewrites
//! the traces from this daemon, for an intended change of the contract only.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    reason = "test code: a broken fixture is the test's failure (clippy.toml allows this in #[test] fns only)"
)]
#[path = "conformance/access.rs"]
mod access;
#[path = "conformance/acp.rs"]
mod acp;
#[path = "conformance/bytes.rs"]
mod bytes;
#[path = "conformance/cases.rs"]
mod cases;
#[path = "conformance/detected.rs"]
mod detected;
#[path = "conformance/extension.rs"]
mod extension;
#[path = "conformance/history.rs"]
mod history;
#[path = "conformance/machine.rs"]
mod machine;
#[path = "conformance/moves.rs"]
mod moves;
#[path = "conformance/reopen.rs"]
mod reopen;
#[path = "conformance/restart.rs"]
mod restart;
#[path = "conformance/rules.rs"]
mod rules;
#[path = "conformance/sign_in.rs"]
mod sign_in;
#[path = "conformance/tail.rs"]
mod tail;
#[path = "conformance/usage.rs"]
mod usage;
#[path = "conformance/v1.rs"]
mod v1;

use localixd_conformance::{Daemon, Failure, Outcome};
use std::path::Path;

/// Where the recorded traces live.
fn here() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/conformance"))
}

fn run(case: &str, body: fn(&mut Daemon) -> Outcome) -> Outcome {
    let binary = Path::new(env!("CARGO_BIN_EXE_localixd"));
    let mut daemon = Daemon::start_with(binary, |home| {
        access::prepare(case, home)?;
        machine::prepare(case, home)?;
        detected::prepare(case, home)?;
        moves::prepare(case, home)?;
        restart::prepare(case, home)?;
        rules::prepare(case, home)?;
        sign_in::prepare(case, home)?;
        v1::prepare(case, home)
    })?;
    body(&mut daemon)?;
    // Every byte is compared but what the case names as noise or ids (`cases::shape`).
    let (noise, ids) = v1::shape(case)
        .or_else(|| tail::shape(case))
        .or_else(|| reopen::shape(case))
        .or_else(|| machine::shape(case))
        .or_else(|| bytes::shape(case))
        .or_else(|| usage::shape(case))
        .or_else(|| extension::shape(case))
        .or_else(|| moves::shape(case))
        .or_else(|| restart::shape(case))
        .or_else(|| rules::shape(case))
        .or_else(|| sign_in::shape(case))
        .or_else(|| acp::shape(case))
        .unwrap_or_else(|| cases::shape(case));
    let lines = daemon
        .trace()
        .lines_unordered(noise, ids, cases::unordered(case));
    localixd_conformance::golden::check(here(), case, &lines)
}

fn check(case: &str, body: fn(&mut Daemon) -> Outcome) {
    if let Err(Failure(why)) = run(case, body) {
        panic!("{case}: {why}");
    }
}

/// One test for each case.
macro_rules! cases {
    ($($case:ident),* $(,)?) => {$(
        #[test]
        fn $case() {
            check(stringify!($case), cases::$case);
        }
    )*};
}

cases!(
    initialize_v2,
    initialize_v1,
    initialize_version_zero_refused,
    v1_client_through_v2_harness,
    v2_client_through_v1_harness,
    session_new_through_harness,
    session_list_partial_then_pending,
    session_list_from_memory,
    session_list_cwd_filter,
    sessions_since_reconnect,
    session_history_expired_mark,
    access_viewer_refused,
    access_ask_nobody_refused,
    access_folder_outside_refused,
    access_relative_folder_refused,
    access_own_folder_refused,
    access_link_outside_refused,
    access_changed_told,
    session_options_and_initial_values,
    tool_and_terminal_cancel_passed,
    elicitation_form_answered,
    elicitation_link_completed,
    session_renamed_told,
    session_open_from_tail,
    session_reopen_without_replay,
    files_write_list_read,
    files_made_moved_deleted,
    files_viewer_reads_only,
    files_watch_told,
    files_bytes_written_and_read,
    git_read_and_changed,
    git_approver_refused,
    machine_info_and_harnesses,
    harnesses_detected_from_cache,
    params_refused_by_the_contract,
    usage_listed_watched_and_refreshed,
    harnesses_refresh_finds_installed,
    extension_plain_client_hears_plain_acp,
    extension_advertised_client_hears_ours,
    session_moved_by_a_plain_client,
    session_reopened_by_a_new_daemon,
    session_options_mark_unguarded_modes,
    session_updates_mark_subagents,
    sign_in_terminal_method_listed,
    sign_in_link_and_form_answered,
);
