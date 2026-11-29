//! A live run's results: per harness, what the scenario measured and counted, and every finding
//! with its message; written as JSON and as a markdown table beside the bench's results
//! (`benches/results/<stamp>-live.{json,md}`, D8).

use super::finding::Finding;
use super::measure::{Machine, Rss};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The milliseconds a step took, each `None` when the step did not finish.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timings {
    /// `initialize`, to its answer.
    pub initialize_ms: Option<f64>,
    /// `session/new` with the harness not yet started, to its answer.
    pub new_session_ms: Option<f64>,
    /// The model set, to its answer.
    pub set_model_ms: Option<f64>,
    /// `session/list` of the work folder, every page.
    pub list_ms: Option<f64>,
    /// `session/resume` after the close, to its answer.
    pub resume_ms: Option<f64>,
}

/// Resident memory at the scenario's three moments.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    /// After `initialize`, before any session.
    pub idle: Option<Rss>,
    /// After the session was made and its options set.
    pub after_session: Option<Rss>,
    /// After both turns.
    pub after_turns: Option<Rss>,
}

/// One turn, from its prompt.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnRun {
    /// The prompt.
    pub prompt: String,
    /// Its first `agent_message_chunk`, ms after the prompt was sent.
    pub first_chunk_ms: Option<f64>,
    /// Its end (`state_update` idle), ms after the prompt was sent.
    pub end_ms: Option<f64>,
    /// Why it ended, as the idle update said.
    pub stop_reason: Option<String>,
    /// The start of what the agent said.
    pub text: String,
}

/// What the work folder's `hello.txt` held after the second turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileOutcome {
    /// The single word `hi`, as asked.
    Hi,
    /// No such file.
    Missing,
    /// Something else, its start.
    Other(String),
}

/// One harness's run.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessRun {
    /// The harness, by id.
    pub harness: String,
    /// Its name and the version the daemon found, from `_ai.localix/harnesses/list`.
    pub harness_name: Option<String>,
    /// The version the daemon found.
    pub harness_version: Option<String>,
    /// The daemon's name and version, from `initialize`'s `info`.
    pub daemon: Option<String>,
    /// The model asked for.
    pub model: String,
    /// The model's value after it was set, as the answer says.
    pub model_set: Option<String>,
    /// The thought level set (the option's first value), when the harness has one.
    pub thought_level: Option<String>,
    /// How long each step took.
    pub timings: Timings,
    /// Resident memory.
    pub memory: Memory,
    /// The two turns.
    pub turns: Vec<TurnRun>,
    /// Updates by kind.
    pub updates: BTreeMap<String, u32>,
    /// Distinct tool calls.
    pub tool_calls: usize,
    /// Questions the daemon put.
    pub asks: u32,
    /// What `hello.txt` held.
    pub file: FileOutcome,
    /// Whether `session/list` of the work folder named the session.
    pub listed: Option<bool>,
    /// The harness's entry of `_ai.localix/usage/list`.
    pub usage: Option<Value>,
    /// Whether `session/resume` answered.
    pub resumed: bool,
    /// What it found wrong.
    pub findings: Vec<Finding>,
}

/// A whole live run.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// When it ran, UTC.
    pub at: String,
    /// The file stamp of that moment.
    #[serde(skip)]
    pub stamp: String,
    /// The machine.
    pub machine: Machine,
    /// The daemon binary run.
    pub daemon: String,
    /// One run per harness asked for.
    pub runs: Vec<HarnessRun>,
}

impl Report {
    /// Every finding of every run.
    pub fn findings(&self) -> impl Iterator<Item = &Finding> {
        self.runs.iter().flat_map(|run| run.findings.iter())
    }

    /// Writes `<stamp>-live.json` and `<stamp>-live.md` into `out` and gives their paths.
    ///
    /// # Errors
    /// What writing either file failed with.
    pub fn write(&self, out: &Path) -> Result<(PathBuf, PathBuf), super::LiveError> {
        let json = out.join(format!("{}-live.json", self.stamp));
        let markdown = out.join(format!("{}-live.md", self.stamp));
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        for (path, text) in [(&json, text), (&markdown, self.markdown())] {
            std::fs::write(path, text).map_err(|source| super::LiveError::Write {
                path: path.clone(),
                source,
            })?;
        }
        Ok((json, markdown))
    }

    /// The report as markdown: the setting, one table with a column per harness, the findings.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut text = format!("# localixd live check ({})\n\n", self.at);
        let machine = serde_json::to_string(&self.machine).unwrap_or_default();
        let _ = writeln!(
            text,
            "- machine: `{machine}`\n- daemon: `{}`\n",
            self.daemon
        );
        let mut header = "| Measure |".to_owned();
        let mut rule = "| --- |".to_owned();
        for run in &self.runs {
            let _ = write!(header, " {} |", run.harness);
            rule.push_str(" --- |");
        }
        let _ = writeln!(text, "{header}\n{rule}");
        for (label, cell) in rows() {
            let cells: Vec<String> = self.runs.iter().map(cell).collect();
            let _ = writeln!(text, "| {label} | {} |", cells.join(" | "));
        }
        let count = self.findings().count();
        let _ = writeln!(text, "\n## Findings ({count})\n");
        for finding in self.findings() {
            let step = serde_json::to_value(finding.step).unwrap_or_default();
            let kind = serde_json::to_value(finding.kind).unwrap_or_default();
            let _ = writeln!(
                text,
                "- {} {step} {kind}: {}",
                finding.harness, finding.detail
            );
            if let Some(message) = &finding.message {
                let _ = writeln!(text, "\n  ```json\n  {message}\n  ```\n");
            }
        }
        text
    }
}

/// A table row: its label and how a run fills its cell.
type Row = (&'static str, fn(&HarnessRun) -> String);

/// The table's rows, in order.
fn rows() -> Vec<Row> {
    vec![
        ("harness, version found", |run| {
            format!(
                "{}, {}",
                text(run.harness_name.as_deref()),
                text(run.harness_version.as_deref())
            )
        }),
        ("daemon", |run| text(run.daemon.as_deref())),
        ("model asked, set", |run| {
            format!("{} → {}", run.model, text(run.model_set.as_deref()))
        }),
        ("thought level", |run| text(run.thought_level.as_deref())),
        ("initialize, ms", |run| ms(run.timings.initialize_ms)),
        ("session/new (cold harness), ms", |run| {
            ms(run.timings.new_session_ms)
        }),
        ("set model, ms", |run| ms(run.timings.set_model_ms)),
        ("turn 1 first chunk / end, ms", |run| turn(run, 0)),
        ("turn 2 first chunk / end, ms", |run| turn(run, 1)),
        ("turn 1 said", |run| {
            run.turns
                .first()
                .map_or_default(|t| t.text.replace('|', "/"))
        }),
        ("session/list, ms", |run| ms(run.timings.list_ms)),
        ("session/resume, ms", |run| ms(run.timings.resume_ms)),
        ("RSS daemon idle / session / turns, MiB", |run| {
            memory(run, |rss| rss.daemon_mib)
        }),
        ("RSS harnesses idle / session / turns, MiB", |run| {
            memory(run, |rss| rss.harnesses_mib)
        }),
        ("updates", |run| {
            format!("{:?}", run.updates).replace('"', "")
        }),
        ("tool calls, asks", |run| {
            format!("{}, {}", run.tool_calls, run.asks)
        }),
        ("hello.txt", |run| format!("{:?}", run.file)),
        ("listed, resumed", |run| {
            format!(
                "{}, {}",
                text(run.listed.map(|l| l.to_string()).as_deref()),
                run.resumed
            )
        }),
        ("findings", |run| run.findings.len().to_string()),
    ]
}

fn text(value: Option<&str>) -> String {
    value.unwrap_or("-").to_owned()
}

fn ms(value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_owned(), |ms| format!("{ms:.1}"))
}

fn turn(run: &HarnessRun, at: usize) -> String {
    run.turns.get(at).map_or_else(
        || "-".to_owned(),
        |turn| format!("{} / {}", ms(turn.first_chunk_ms), ms(turn.end_ms)),
    )
}

fn memory(run: &HarnessRun, of: fn(&Rss) -> f64) -> String {
    let cell =
        |rss: Option<Rss>| rss.map_or_else(|| "-".to_owned(), |rss| format!("{:.1}", of(&rss)));
    let memory = &run.memory;
    format!(
        "{} / {} / {}",
        cell(memory.idle),
        cell(memory.after_session),
        cell(memory.after_turns)
    )
}
