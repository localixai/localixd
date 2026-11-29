//! The shell's files call on its hot path, with a budget (V7, test-criterion-bench): a call slower
//! than its budget fails `cargo bench -p localixd --bench files` (the gate is `localixd-bench`'s).
//!
//! `files/list` of a folder of 5,000 entries (`LIST_ENTRIES`, the most a list answers: a
//! `node_modules/.bin` or a folder of generated files), carried out as the core's
//! `ReadCall::Files` is (`localixd::files::carry`): the root kept inside itself by its real
//! path, every entry `lstat`ed, folders first in the order a person reads, all on the blocking
//! pool. The files panel opens a folder on it while a person waits: one frame of the web's
//! tree (16 ms) is too tight for a folder this size on a disk, a tenth of a second is what a
//! click may take before it feels slow, so the budget is 50 ms for the largest folder a list
//! answers, the folder in the page cache (this measures the daemon's work, not the disk).

use std::error::Error;
use std::hint::black_box;
use std::io::Write as _;
use std::process::ExitCode;
use std::time::Duration;

use localixd::files::{FilesLink, carry};
use localixd_bench::Bench;
use localixd_contracts::ext::files::{LIST_ENTRIES, RelativePath};
use localixd_core::{FilesCall, FilesDone, FilesOp};

/// Measured: 8.5 ms (median; an Apple silicon laptop, 2026-11-28, `cargo bench`).
const LIST: Duration = Duration::from_millis(50);

fn run() -> Result<ExitCode, Box<dyn Error>> {
    let dir = tempfile::TempDir::new()?;
    let root = std::fs::canonicalize(dir.path())?;
    for n in 0..LIST_ENTRIES {
        if n % 10 == 0 {
            std::fs::create_dir(root.join(format!("dir{n}")))?;
        } else {
            std::fs::write(root.join(format!("file{n}.rs")), "pub fn f() {}\n")?;
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let base: Vec<_> = std::env::vars_os().collect();
    let link = runtime.block_on(async { FilesLink::start(base.into()) });
    let call = FilesCall {
        root: root.to_string_lossy().into_owned(),
        op: FilesOp::List {
            path: RelativePath::root(),
        },
    };
    let list = || runtime.block_on(carry(&link, call.clone()));
    // The fixture is what the budget is argued from: every entry answered, none cut.
    match list() {
        Ok(FilesDone::Listed(listed)) if listed.entries.len() == LIST_ENTRIES => {}
        other => return Err(format!("the fixture's list: {other:?}").into()),
    }
    let mut bench = Bench::from_args();
    bench.measure("files/list, a folder of 5,000 entries", LIST, || {
        black_box(list().is_ok());
    });
    Ok(bench.finish())
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        // A line that does not reach stderr changes nothing: the run fails either way.
        let _said = writeln!(std::io::stderr(), "files bench: {error}");
        ExitCode::FAILURE
    })
}
