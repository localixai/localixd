//! The bench of the daemon (AGENTS.md V8): black-box workloads against the `localixd` release
//! binary, started as `localixd acp --embedded` with the test kit's fake agent as its one harness
//! (`fake-agent bench`: its sessions made up front, no model, no network). It measures resident
//! memory at rest and with sessions of a long history held, the start, a prompt's round trip, a
//! session opened from its tail, the list of many sessions, the executable's size and CPU at
//! rest; writes the figures with the machine and the versions to `benches/results/` (D8) as JSON
//! and Markdown; and fails when a median is over its absolute budget
//! (`benches/compare-budgets.json`).
//!
//! `benches/compare.sh [--runs N] [--quick]` builds the release and runs it;
//! `compare --gate <results.json>` judges a results file again without running anything.

mod args;
mod client;
mod daemon;
mod gate;
mod home;
mod report;
mod stats;
mod workloads;

use args::Args;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;
use workloads::{Runs, Subject};

/// Why a run could not be measured.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct Failure(String);

impl Failure {
    /// A failure said in words.
    pub(crate) fn new(why: impl Into<String>) -> Self {
        Self(why.into())
    }

    /// A failure of the system's, with what was being done.
    pub(crate) fn io(what: &str, error: &std::io::Error) -> Self {
        Self(format!("{what}: {error}"))
    }

    /// The same failure, named by what was being done when it came: a workload, a request.
    pub(crate) fn during(self, what: &str) -> Self {
        Self(format!("{what}: {}", self.0))
    }
}

/// What the workloads are made of.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    /// The fake agent's executable (`fake-agent`, run as `fake-agent bench ...`).
    pub(crate) harness: PathBuf,
    /// Runs of every workload.
    pub(crate) runs: usize,
    /// Warm starts per run.
    pub(crate) warm_starts: usize,
    /// Sessions opened from their tail and held.
    pub(crate) held: u32,
    /// The bytes of each held session's history.
    pub(crate) history_bytes: u64,
    /// Turns timed per run.
    pub(crate) rounds: usize,
    /// Turns before the timed ones.
    pub(crate) warm_turns: usize,
    /// Sessions in the listed harness.
    pub(crate) listed: u32,
    /// Whole walks of the list per run.
    pub(crate) walks: usize,
    /// How long the daemon is left at rest when its rest is measured.
    pub(crate) idle: Duration,
    /// How long it settles before that.
    pub(crate) settle: Duration,
}

impl Plan {
    /// The plan as the results file has it.
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "runs": self.runs, "warmStarts": self.warm_starts, "held": self.held,
            "historyBytes": self.history_bytes, "rounds": self.rounds,
            "warmTurns": self.warm_turns, "listed": self.listed, "walks": self.walks,
            "idleSeconds": self.idle.as_secs(), "settleSeconds": self.settle.as_secs(),
        })
    }
}

/// Says a line of progress on stderr; a line that does not reach it changes no figure.
fn say(line: &str) {
    let _said = writeln!(std::io::stderr().lock(), "compare: {line}");
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(failure) => {
            say(&failure.to_string());
            ExitCode::from(2)
        }
    }
}

/// Runs what the arguments ask; `true` when the gate passed.
fn run() -> Result<bool, Failure> {
    let args = Args::parse(std::env::args().skip(1))?;
    let text = std::fs::read_to_string(&args.budgets).map_err(|e| Failure::io("budgets", &e))?;
    let rules = gate::rules(&text)?;
    if let Some(path) = &args.judge {
        let text = std::fs::read_to_string(path).map_err(|e| Failure::io("results", &e))?;
        let results = serde_json::from_str(&text)
            .map_err(|e| Failure::new(format!("the results are not JSON: {e}")))?;
        return Ok(verdicts_said(&gate::judge(
            &gate::medians_of(&results),
            &rules,
        )));
    }
    let subject = args.daemon.clone();
    // The head asks the daemon its version: its first launch, so the system's check of an
    // executable it has not run yet (macOS assesses a new file once, hundreds of ms) is never in
    // a cold start's figure.
    let head = args.head(std::slice::from_ref(&subject));
    let mut runs: Runs = BTreeMap::new();
    for run in 0..args.plan.runs {
        say(&format!("run {} of {}", run + 1, args.plan.runs));
        workloads::start(&subject, &args.plan, &mut runs).map_err(|f| f.during("start"))?;
        workloads::prompt(&subject, &args.plan, &mut runs).map_err(|f| f.during("prompt"))?;
        workloads::list(&subject, &args.plan, &mut runs).map_err(|f| f.during("list"))?;
        workloads::held(&subject, &args.plan, &mut runs).map_err(|f| f.during("held"))?;
    }
    sizes(&subject, &mut runs);
    let figures: report::Figures = runs
        .into_iter()
        .filter_map(|(metric, values)| Some((metric.to_owned(), stats::Figure::of(values)?)))
        .collect();
    let medians = figures
        .iter()
        .map(|(metric, figure)| (metric.clone(), figure.median))
        .collect();
    let verdicts = gate::judge(&medians, &rules);
    let results = report::results(&figures, &verdicts, head, &args.plan);
    if let Some(out) = &args.out {
        write(out, &results)?;
    }
    say(&report::markdown(&results));
    Ok(verdicts_said(&verdicts))
}

/// (6) The executable's size, raw and gzipped as a release ships it.
fn sizes(subject: &Subject, runs: &mut Runs) {
    let [program] = subject.command.as_slice() else {
        return;
    };
    let Ok(meta) = std::fs::metadata(program) else {
        return;
    };
    runs.insert("binary_mib", vec![stats::mib(meta.len() >> 10)]);
    let gzipped = std::process::Command::new("gzip")
        .args(["-9", "-c"])
        .arg(program)
        .output()
        .ok()
        .filter(|out| out.status.success());
    if let Some(out) = gzipped {
        let bytes = u64::try_from(out.stdout.len()).unwrap_or(u64::MAX);
        runs.insert("binary_gz_mib", vec![stats::mib(bytes >> 10)]);
    }
}

/// Writes the results as `<stamp>-localixd.json` and `.md` in `out`.
fn write(out: &std::path::Path, results: &serde_json::Value) -> Result<(), Failure> {
    let stamp = report::said("date", &["-u", "+%Y-%m-%dT%H%M"]);
    let io = |e: std::io::Error| Failure::io("results", &e);
    std::fs::create_dir_all(out).map_err(io)?;
    let json = serde_json::to_string_pretty(results).map_err(|e| Failure::new(e.to_string()))?;
    let path = out.join(format!("{stamp}-localixd.json"));
    std::fs::write(&path, json + "\n").map_err(io)?;
    std::fs::write(path.with_extension("md"), report::markdown(results)).map_err(io)?;
    say(&format!("written {}", path.display()));
    Ok(())
}

/// Says each verdict; `true` when every one passed.
fn verdicts_said(verdicts: &[gate::Verdict]) -> bool {
    for verdict in verdicts {
        let mark = if verdict.pass { "pass" } else { "FAIL" };
        say(&format!("{mark} {}: {}", verdict.metric, verdict.why));
    }
    verdicts.iter().all(|verdict| verdict.pass)
}
