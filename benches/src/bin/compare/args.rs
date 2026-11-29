//! The command line of `compare`, and the head of its results: when, where, what ran.
//!
//! ```text
//! compare [--rust <executable>] [--fake-agent <executable>] [--runs N] [--quick] [--listed N]
//!         [--out <folder>] [--budgets <file>] [--note <text>] [--held N] [--history-mb N]
//! compare --gate <results.json> [--budgets <file>]
//! ```
//!
//! `--rust` defaults to `target/release/localixd`, `--fake-agent` to `target/release/fake-agent`
//! (the test kit's, `cargo build --release -p localixd-testkit --bin fake-agent`); `--out`
//! defaults to `benches/results/` for a full run, and a `--quick` run (small sizes, one run, a
//! short rest) writes nothing unless it is given.
//! `--held` and `--history-mb` change the held sessions' count and history, to profile one.

use crate::report::said;
use crate::workloads::Subject;
use crate::{Failure, Plan};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The repository (this workspace's root).
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// What the command line asks.
#[derive(Debug)]
pub(crate) struct Args {
    /// The daemon.
    pub(crate) daemon: Subject,
    /// The workloads' sizes.
    pub(crate) plan: Plan,
    /// The budgets file.
    pub(crate) budgets: PathBuf,
    /// Where the results go; `None` writes nothing.
    pub(crate) out: Option<PathBuf>,
    /// A results file to judge again instead of running.
    pub(crate) judge: Option<PathBuf>,
    /// Words written beside the figures.
    pub(crate) note: Option<String>,
}

impl Args {
    /// Reads the arguments after the program's name.
    pub(crate) fn parse(mut argv: impl Iterator<Item = String>) -> Result<Self, Failure> {
        let mut rust = repository().join("target/release/localixd");
        let mut fake = repository().join("target/release/fake-agent");
        let (mut runs, mut quick, mut out, mut judge, mut note) = (None, false, None, None, None);
        let (mut held, mut mb): (Option<u32>, Option<u64>) = (None, None);
        let mut listed = None;
        let mut budgets = repository().join("benches/compare-budgets.json");
        while let Some(flag) = argv.next() {
            if flag == "--quick" {
                quick = true;
                continue;
            }
            let value = argv
                .next()
                .ok_or_else(|| Failure::new(format!("{flag} wants a value")))?;
            match flag.as_str() {
                "--fake-agent" => fake = PathBuf::from(value),
                "--rust" => rust = PathBuf::from(value),
                "--runs" => runs = Some(value.parse().map_err(|_bad| Failure::new("--runs N"))?),
                "--out" => out = Some(PathBuf::from(value)),
                "--budgets" => budgets = PathBuf::from(value),
                "--gate" => judge = Some(PathBuf::from(value)),
                "--note" => note = Some(value),
                "--listed" => {
                    listed = Some(value.parse().map_err(|_bad| Failure::new("--listed N"))?);
                }
                "--held" => held = Some(value.parse().map_err(|_bad| Failure::new("--held N"))?),
                "--history-mb" => {
                    mb = Some(
                        value
                            .parse()
                            .map_err(|_bad| Failure::new("--history-mb N"))?,
                    );
                }
                other => return Err(Failure::new(format!("unknown argument {other}"))),
            }
        }
        let mut plan = if quick { quick_plan() } else { full_plan() };
        plan.runs = runs.unwrap_or(plan.runs);
        plan.held = held.unwrap_or(plan.held);
        plan.listed = listed.unwrap_or(plan.listed);
        plan.history_bytes = mb.map_or(plan.history_bytes, |mb| mb * 1_000_000);
        plan.harness = fake;
        let out = out.or_else(|| (!quick).then(|| repository().join("benches/results")));
        Ok(Self {
            daemon: Subject {
                name: "localixd",
                command: vec![rust.into_os_string()],
            },
            plan,
            budgets,
            out,
            judge,
            note,
        })
    }

    /// The head of the results: the moment, the machine, the versions, the plan, the note.
    pub(crate) fn head(&self, subjects: &[Subject]) -> Map<String, Value> {
        let repo = repository().display().to_string();
        let mut versions = Map::new();
        for subject in subjects {
            let command: Vec<String> = subject
                .command
                .iter()
                .map(|part| part.to_string_lossy().into_owned())
                .collect();
            let program = command.first().map_or("", String::as_str);
            let args: Vec<&str> = command.iter().skip(1).map(String::as_str).collect();
            let version = said(program, &[args.as_slice(), &["--version"]].concat());
            let shown = json!({ "command": command, "version": version });
            versions.insert(subject.name.to_owned(), shown);
        }
        versions.insert(
            "rustc".to_owned(),
            Value::from(said("rustc", &["--version"])),
        );
        let commit = said("git", &["-C", &repo, "rev-parse", "--short", "HEAD"]);
        let changed = said("git", &["-C", &repo, "status", "--porcelain"]);
        let changed = changed.lines().filter(|line| !line.is_empty()).count();
        versions.insert(
            "commit".to_owned(),
            json!({ "head": commit, "changedFiles": changed }),
        );
        let mut head = Map::new();
        head.insert(
            "at".to_owned(),
            Value::from(said("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"])),
        );
        head.insert("machine".to_owned(), crate::report::machine());
        head.insert("versions".to_owned(), Value::Object(versions));
        head.insert("plan".to_owned(), self.plan.to_json());
        if let Some(note) = &self.note {
            head.insert("note".to_owned(), Value::from(note.as_str()));
        }
        head
    }
}

/// The workloads as the task names them: 50 sessions of a 21 MB history, 10,000 listed,
/// 200 prompts, 60 s at rest; five runs of each.
fn full_plan() -> Plan {
    Plan {
        harness: repository().join("target/release/fake-agent"),
        runs: 5,
        warm_starts: 5,
        held: 50,
        history_bytes: 21_000_000,
        rounds: 200,
        warm_turns: 20,
        listed: 10_000,
        walks: 20,
        idle: Duration::from_secs(60),
        settle: Duration::from_secs(5),
    }
}

/// A smoke run of every workload in seconds: the bench itself checked, no figure kept.
fn quick_plan() -> Plan {
    Plan {
        runs: 1,
        warm_starts: 2,
        held: 3,
        history_bytes: 2_000_000,
        rounds: 20,
        warm_turns: 2,
        listed: 500,
        walks: 2,
        idle: Duration::from_secs(2),
        settle: Duration::from_secs(1),
        ..full_plan()
    }
}
