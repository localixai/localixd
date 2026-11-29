//! The `localixd` executable: the process and its exit code, nothing else (proj-lib-main-split).

use std::process::ExitCode;

fn main() -> ExitCode {
    localixd::cli::run(std::env::args_os())
}
