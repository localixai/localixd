//! The budget gate every crate's criterion benchmarks run under (AGENTS.md V7,
//! test-criterion-bench): a bench measures each hot call with [`Bench::measure`], naming how long
//! one call may take, and [`Bench::finish`] fails the run when a call's median is over its
//! budget. Only a measuring run (`cargo bench`) is held to the budgets; `cargo test --benches`
//! runs each call once and times nothing.
//!
//! A budget is what the caller may spend, argued from what waits on the call (a frame of the
//! web, a client's request), never the measurement itself; the figures measured on the machine
//! that set a budget are written beside it. Each crate keeps its benches in its own `benches/`
//! and takes this crate as a dev-dependency (R5): nothing in working code names it.

use std::io::Write;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use criterion::Criterion;

/// One call measured: its name, how long it may take, and the median it took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The call, as criterion names it.
    pub name: &'static str,
    /// How long one call may take.
    pub budget: Duration,
    /// The median of one call over criterion's samples; `None` when nothing was timed.
    pub median: Option<Duration>,
}

impl Outcome {
    /// Whether the call took longer than its budget.
    #[must_use]
    pub fn over(&self) -> bool {
        self.median.is_some_and(|median| median > self.budget)
    }
}

/// Criterion, configured from the command line, and what it measured.
pub struct Bench {
    criterion: Criterion,
    outcomes: Vec<Outcome>,
    measuring: bool,
}

impl Bench {
    /// A bench configured as `cargo bench` or `cargo test --benches` started it.
    #[must_use]
    pub fn from_args() -> Self {
        Self {
            criterion: Criterion::default().configure_from_args(),
            outcomes: Vec::with_capacity(16),
            measuring: std::env::args().any(|arg| arg == "--bench"),
        }
    }

    /// Runs `call` under criterion as `name`, keeping the median time of one call.
    pub fn measure(&mut self, name: &'static str, budget: Duration, mut call: impl FnMut()) {
        let mut samples: Vec<Duration> = Vec::with_capacity(128);
        self.criterion.bench_function(name, |bencher| {
            bencher.iter_custom(|iters| {
                let start = Instant::now();
                for _ in 0..iters {
                    call();
                }
                let elapsed = start.elapsed();
                let per = elapsed
                    .checked_div(u32::try_from(iters).unwrap_or(u32::MAX))
                    .unwrap_or(elapsed);
                samples.push(per);
                elapsed
            });
        });
        self.outcomes.push(Outcome {
            name,
            budget,
            median: median(&mut samples),
        });
    }

    /// Ends the run: each budget said on stderr, and a failure when a call is over its budget.
    pub fn finish(self) -> ExitCode {
        self.criterion.final_summary();
        if !self.measuring {
            return ExitCode::SUCCESS;
        }
        let mut err = std::io::stderr().lock();
        for outcome in &self.outcomes {
            let Outcome {
                name,
                budget,
                median,
            } = outcome;
            let verdict = if outcome.over() { "OVER" } else { "within" };
            // A line that does not reach stderr changes nothing the gate decides.
            let _said = writeln!(
                err,
                "budget {name}: median {median:?}, {verdict} {budget:?}"
            );
        }
        if gate(&self.outcomes) {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    }
}

/// The middle of `samples` (the upper one of two), sorting them; `None` for none.
fn median(samples: &mut [Duration]) -> Option<Duration> {
    samples.sort_unstable();
    samples.get(samples.len() / 2).copied()
}

/// Whether every call is within its budget.
#[must_use]
pub fn gate(outcomes: &[Outcome]) -> bool {
    !outcomes.iter().any(Outcome::over)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(median: Option<u64>, budget: u64) -> Outcome {
        Outcome {
            name: "call",
            budget: Duration::from_micros(budget),
            median: median.map(Duration::from_micros),
        }
    }

    #[test]
    fn a_call_over_its_budget_fails_the_gate_and_one_at_it_does_not() {
        assert!(gate(&[outcome(Some(10), 10), outcome(None, 1)]));
        assert!(!gate(&[outcome(Some(10), 10), outcome(Some(11), 10)]));
        assert!(gate(&[]));
    }

    #[test]
    fn the_median_is_the_middle_sample_whatever_the_order() {
        let mut samples = [5, 1, 3].map(Duration::from_nanos);
        assert_eq!(median(&mut samples), Some(Duration::from_nanos(3)));
        assert_eq!(median(&mut []), None);
    }
}
