//! What a live run found wrong: each finding names the harness, the step, what kind of thing it
//! is and the message it is about, so a report says exactly what went on the wire.

use serde::Serialize;
use serde_json::Value;

/// A step of the live scenario, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    /// The daemon process started.
    Start,
    /// `initialize`.
    Initialize,
    /// `_ai.localix/harnesses/list`, for the harness's name and version.
    Harnesses,
    /// `session/new` naming the harness.
    NewSession,
    /// The model chosen with `session/set_config_option`.
    SetModel,
    /// The thought level chosen, when the harness has one.
    SetThought,
    /// The first prompt and its turn.
    FirstTurn,
    /// The second prompt (the file) and its turn.
    SecondTurn,
    /// `session/list` (filtered by the work folder in the scenario).
    List,
    /// The wait for `_ai.localix/sessions/pending` to name nothing (`live --only list`).
    Pending,
    /// `_ai.localix/usage/list`.
    Usage,
    /// `session/close`.
    Close,
    /// `session/resume`.
    Resume,
}

/// What kind of thing a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    /// A message, either way, that does not match its method's type in the official v2 schema
    /// or in `ai.localix.schema.json`.
    Schema,
    /// A line, answer or notification that did not parse into its typed form.
    Parse,
    /// An answer that is a JSON-RPC error.
    Error,
    /// Nothing came by the step's deadline, or the daemon ended.
    Missing,
    /// The scenario could not go on as written: a model not offered, a session not listed.
    Scenario,
}

/// One thing a live run found wrong.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// The harness the run was of.
    pub harness: String,
    /// The step it happened in.
    pub step: Step,
    /// What kind of thing it is.
    pub kind: FindingKind,
    /// What is wrong.
    pub detail: String,
    /// The whole message it is about, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<Value>,
}

/// The findings of one harness's run, each stamped with the step it came in.
#[derive(Debug)]
pub(crate) struct Findings {
    harness: String,
    step: Step,
    items: Vec<Finding>,
}

impl Findings {
    /// None yet, for the run of `harness`.
    pub(crate) fn new(harness: &str) -> Self {
        Self {
            harness: harness.to_owned(),
            step: Step::Start,
            items: Vec::new(),
        }
    }

    /// The step that findings from now on come in.
    pub(crate) const fn at(&mut self, step: Step) {
        self.step = step;
    }

    /// Adds a finding of `kind` about `message`.
    pub(crate) fn add(&mut self, kind: FindingKind, detail: String, message: Option<&Value>) {
        self.items.push(Finding {
            harness: self.harness.clone(),
            step: self.step,
            kind,
            detail,
            message: message.cloned(),
        });
    }

    /// Every finding so far.
    #[cfg(test)]
    pub(crate) fn all(&self) -> &[Finding] {
        &self.items
    }

    /// Every finding, taken.
    pub(crate) fn take(&mut self) -> Vec<Finding> {
        std::mem::take(&mut self.items)
    }
}
