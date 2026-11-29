//! The live check: `localixd acp --embedded` with a person's own folder and harnesses, driven
//! through one scenario per harness as a client drives it, and every message, both ways, held to
//! the official schema of the ACP version the run speaks (v2 by default, stable v1 with
//! `--acp 1`) and to `ai.localix.schema.json`. Nothing that speaks the protocol here is written
//! by hand: requests and answers are that version's SDK's typed values and our contract's
//! ([`wire`], `speak`), what comes back is parsed into its typed form, and a mismatch or a
//! parse failure is a finding in the report, never a crash. The `live` binary runs it; its
//! results go to `benches/results/<stamp>-live.{json,md}`.

mod client;
mod finding;
pub mod list;
mod measure;
mod options;
mod report;
mod scenario;
mod seen;
mod speak;
mod wire;

pub use finding::{Finding, FindingKind, Step};
pub use measure::{Machine, Rss};
pub use report::{FileOutcome, HarnessRun, Memory, Report, Timings, TurnRun};

use localixd_contracts::acp::SessionConfigValueId;
use localixd_contracts::ids::HarnessId;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// The first prompt: a reply alone.
pub const REPLY_PROMPT: &str = "Reply with exactly the word OK and nothing else.";
/// The second prompt: a file made, which a harness asks permission for.
pub const FILE_PROMPT: &str = "Create a file named hello.txt in the current folder containing the single word hi. Do nothing else.";

/// Why a live run could not be made or kept (what it found wrong are findings, not these).
#[derive(Debug, thiserror::Error)]
pub enum LiveError {
    /// A `--harness` that is not `<id>=<model value>`.
    #[error("not <harness id>=<model value>: {0:?}")]
    Harness(String),
    /// A `--harness` whose id is not a harness id.
    #[error("--harness: {0}")]
    HarnessId(#[from] localixd_contracts::ids::IdError),
    /// A results file could not be written.
    #[error("writing {}: {source}", path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// The report did not become JSON.
    #[error("encoding the report: {0}")]
    Encode(#[from] serde_json::Error),
}

/// One harness to run, and the model value to choose for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessSpec {
    /// The harness, by id.
    pub id: HarnessId,
    /// The value of its model option to set (a value the model select offers).
    pub model: SessionConfigValueId,
}

impl HarnessSpec {
    /// `<harness id>=<model value>`, as `--harness` takes it.
    ///
    /// # Errors
    /// [`LiveError::Harness`] when there is no `=` or the value is empty, [`LiveError::HarnessId`]
    /// when the id is not a harness id.
    pub fn parse(text: &str) -> Result<Self, LiveError> {
        let refused = || LiveError::Harness(text.to_owned());
        let (id, model) = text.split_once('=').ok_or_else(refused)?;
        let id = HarnessId::try_from(id.to_owned())?;
        if model.is_empty() {
            return Err(refused());
        }
        Ok(Self {
            id,
            model: SessionConfigValueId::new(model),
        })
    }
}

/// What a live run runs, and how long it waits.
#[derive(Debug, Clone)]
pub struct Config {
    /// The `localixd` binary.
    pub daemon: PathBuf,
    /// The daemon's folder (`LOCALIXD_HOME`), with the harnesses it is to run.
    pub home: PathBuf,
    /// The folder sessions work in: absolute, existing, by its real path.
    pub work: PathBuf,
    /// The harnesses, each run on a daemon of its own, in order.
    pub harnesses: Vec<HarnessSpec>,
    /// The two prompts, [`REPLY_PROMPT`] and [`FILE_PROMPT`] unless a test scripts others.
    pub prompts: [String; 2],
    /// Variables added to the daemon's environment.
    pub env: Vec<(String, String)>,
    /// The longest wait for one answer (`session/new` includes a harness's cold start).
    pub answer_within: Duration,
    /// The longest wait for one turn to end.
    pub turn_within: Duration,
    /// The ACP version the client speaks: v2 unless asked (`--acp 1`).
    pub acp: crate::Version,
}

impl Config {
    /// A run of `harnesses` on `daemon` with `home` and `work`, the scenario's own prompts and
    /// waits.
    #[must_use]
    pub fn new(daemon: PathBuf, home: PathBuf, work: PathBuf, harnesses: Vec<HarnessSpec>) -> Self {
        Self {
            daemon,
            home,
            work,
            harnesses,
            prompts: [REPLY_PROMPT.to_owned(), FILE_PROMPT.to_owned()],
            env: Vec::new(),
            answer_within: Duration::from_secs(120),
            turn_within: Duration::from_secs(600),
            acp: crate::Version::V2,
        }
    }
}

/// Runs the scenario for every harness of `config`, each on a daemon of its own.
#[must_use]
pub fn run(config: &Config) -> Report {
    let (at, stamp) = measure::stamp(SystemTime::now());
    let runs = config
        .harnesses
        .iter()
        .map(|spec| scenario::run(config, spec))
        .collect();
    Report {
        at,
        stamp,
        machine: measure::machine(),
        daemon: config.daemon.display().to_string(),
        runs,
    }
}
