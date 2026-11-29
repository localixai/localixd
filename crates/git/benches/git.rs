//! The status parser's hot calls, with budgets (V7, test-criterion-bench): a call slower than its
//! budget fails `cargo bench -p localixd-git` (the gate is `localixd-bench`'s).
//!
//! The output is a large repository's: paths of 40 to 70 bytes under nested folders, the record
//! kinds mixed as a big change set mixes them. Budgets are what the call may spend, not what it
//! measures: the Git panel reads a status on open and on every settled change of the folder, and
//! git itself takes tens of milliseconds on such a tree, so the parse gets a few milliseconds.
//!
//! - `status 5000 files`: the most a status answers (`GIT_FILES`), every file kept and filtered
//!   by a hidden folder as the daemon's own folder makes it: 5 ms.
//! - `status 16 MiB, stopping at the cap`: the most output a run reads (`OUTPUT_BYTES`), all
//!   untracked (a `node_modules` that is not ignored); the parse stops past 5000 files, so it
//!   costs what the cap costs and not the output: 5 ms.
//! - `status 100000 files, no cap`: raw throughput, every file read: 100 ms (20 ns a byte would
//!   be slower than git writes it).
//!
//! Measured when the budgets were set (2026-11-28, Apple silicon laptop, `cargo bench`): 0.69 ms,
//! 0.22 ms and 7.7 ms.

use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_contracts::ext::git::GIT_FILES;
use localixd_git::{Hide, OUTPUT_BYTES, parse_status};

/// `count` records of a large repository's status, the headers first.
fn output(count: usize, untracked_only: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(count * 96);
    out.extend_from_slice(b"# branch.oid 4f1c2a0e9d8b7c6a5f4e3d2c1b0a998877665544\0");
    out.extend_from_slice(
        b"# branch.head main\0# branch.upstream origin/main\0# branch.ab +3 -12\0",
    );
    for n in 0..count {
        let path = format!(
            "packages/module-{:03}/src/feature-{n:06}/component.test.rs",
            n % 997
        );
        let kind = if untracked_only { 3 } else { n % 5 };
        match kind {
            0 => out.extend_from_slice(
                format!("1 .M N... 100644 100644 100644 a1b2c3 d4e5f6 {path}\0").as_bytes(),
            ),
            1 => out.extend_from_slice(
                format!("1 M. N... 100644 100644 100644 a1b2c3 d4e5f6 {path}\0").as_bytes(),
            ),
            2 => out.extend_from_slice(
                format!("2 R. N... 100644 100644 100644 a1b2c3 d4e5f6 R96 {path}\0old/{path}\0")
                    .as_bytes(),
            ),
            _ => out.extend_from_slice(format!("? {path}\0").as_bytes()),
        }
    }
    out
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    let changes = output(GIT_FILES, false);
    let hide = Hide::new(["/work/repo/.localixd/daemon.db".to_owned()]);
    bench.measure("status 5000 files", Duration::from_millis(5), || {
        let parsed = parse_status(black_box(&changes), GIT_FILES, |file| {
            !hide.covers("/work/repo", &file.path)
        });
        black_box(parsed);
    });
    let mut flood = output(OUTPUT_BYTES / 64, true);
    flood.truncate(OUTPUT_BYTES);
    bench.measure(
        "status 16 MiB, stopping at the cap",
        Duration::from_millis(5),
        || {
            black_box(parse_status(black_box(&flood), GIT_FILES, |_| true));
        },
    );
    let many = output(100_000, false);
    bench.measure(
        "status 100000 files, no cap",
        Duration::from_millis(100),
        || {
            black_box(parse_status(black_box(&many), usize::MAX, |_| true));
        },
    );
    bench.finish()
}
