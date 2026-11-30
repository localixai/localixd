//! A warm-up's report to the core: every step and where it stands, sent whole each time one moves
//! (`Input::Preparing`), so every client can show it as it goes. A warm-up with nothing to do
//! sends nothing; one that sent anything ends with its steps `done`.

use localixd_contracts::ext::harnesses::{
    HarnessesPreparing, PreparingKind, PreparingState, PreparingStep,
};
use localixd_contracts::ids::HarnessId;
use localixd_core::Input;

use crate::adapters::Mailbox;
use crate::shell::Mail;

/// The steps of one warm-up, and where they go.
pub(super) struct Report<'a> {
    mailbox: Option<&'a Mailbox>,
    steps: Vec<PreparingStep>,
    sent: bool,
}

impl<'a> Report<'a> {
    pub(super) const fn new(mailbox: Option<&'a Mailbox>) -> Self {
        Self {
            mailbox,
            steps: Vec::new(),
            sent: false,
        }
    }

    /// A step added, waiting; its place.
    pub(super) fn add(
        &mut self,
        kind: PreparingKind,
        harness: Option<HarnessId>,
        name: Option<String>,
        version: Option<String>,
    ) -> usize {
        self.steps.push(PreparingStep {
            kind,
            harness,
            name,
            version,
            state: PreparingState::Waiting,
            error: None,
        });
        self.steps.len() - 1
    }

    /// Step `at` runs now.
    pub(super) async fn run(&mut self, at: usize) {
        self.set(at, PreparingState::Running, None).await;
    }

    /// Step `at` ended, well or with why not.
    pub(super) async fn end(&mut self, at: usize, ended: Result<(), String>) {
        match ended {
            Ok(()) => self.set(at, PreparingState::Done, None).await,
            Err(why) => self.set(at, PreparingState::Failed, Some(why)).await,
        }
    }

    /// Every step still waiting fails with `why`.
    pub(super) fn fail_waiting(&mut self, why: &str) {
        for step in &mut self.steps {
            if step.state == PreparingState::Waiting {
                step.state = PreparingState::Failed;
                step.error = Some(why.to_owned());
            }
        }
    }

    /// The steps sent once more, ended, when any was sent.
    pub(super) async fn finish(&mut self) {
        if self.sent {
            self.send(true).await;
        }
    }

    async fn set(&mut self, at: usize, state: PreparingState, error: Option<String>) {
        if let Some(step) = self.steps.get_mut(at) {
            step.state = state;
            step.error = error;
        }
        self.send(false).await;
    }

    async fn send(&mut self, done: bool) {
        self.sent = true;
        let Some(mailbox) = self.mailbox else {
            return;
        };
        let report = HarnessesPreparing {
            steps: self.steps.clone(),
            done,
        };
        drop(mailbox.send(Mail::Input(Input::Preparing(report))).await);
    }
}
