//! One session's foreground lane, as v2 has it (TypeScript `fake-lane.ts`): one turn at a time,
//! a prompt sent meanwhile held and inserted in the order received, and a cancel that stops the
//! turn and answers every held prompt `-32800`.

use super::abort::Abort;
use super::error::RpcError;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use tokio::sync::{oneshot, watch};

/// The foreground work that holds a session: its cancel, and when it reported idle.
#[derive(Debug, Clone, Default)]
pub(super) struct Active {
    /// Raised by `session/cancel`.
    pub(super) abort: Abort,
    /// Raised once the turn reported idle.
    pub(super) done: Abort,
}

/// The id of the message a prompt inserted (or will), shared by every prompt of its
/// `idempotencyKey`.
#[derive(Debug, Clone)]
pub(super) struct Known(Rc<watch::Sender<Option<Result<String, RpcError>>>>);

impl Default for Known {
    fn default() -> Self {
        Self(Rc::new(watch::channel(None).0))
    }
}

impl Known {
    /// Settles it.
    pub(super) fn set(&self, inserted: Result<String, RpcError>) {
        self.0.send_replace(Some(inserted));
    }

    /// Waits until it is settled.
    ///
    /// # Errors
    /// What the insertion failed with.
    pub(super) async fn get(&self) -> Result<String, RpcError> {
        let mut seen = self.0.subscribe();
        let settled = seen.wait_for(Option::is_some).await;
        settled
            .ok()
            .and_then(|settled| settled.clone())
            .unwrap_or_else(|| Err(RpcError::cancelled()))
    }
}

/// How a prompt takes the lane: at once, or when its turn comes.
#[derive(Debug)]
pub(super) enum Taken {
    /// The lane was free.
    Now(Active),
    /// Held behind the turn and the prompts before it.
    Held(oneshot::Receiver<Result<Active, RpcError>>),
}

impl Taken {
    /// The lane, once it is this prompt's.
    ///
    /// # Errors
    /// `-32800` when a cancel refused the held prompt.
    pub(super) async fn get(self) -> Result<Active, RpcError> {
        match self {
            Self::Now(active) => Ok(active),
            Self::Held(going) => going.await.unwrap_or_else(|_| Err(RpcError::cancelled())),
        }
    }
}

/// The lane.
#[derive(Debug, Default)]
pub(super) struct Lane {
    /// The turn holding the lane, from its prompt's insertion until it reported idle.
    pub(super) current: Option<Active>,
    /// Each `idempotencyKey` seen, with the id of the message it inserted (or will).
    pub(super) keys: HashMap<String, Known>,
    held: VecDeque<oneshot::Sender<Result<Active, RpcError>>>,
}

impl Lane {
    /// Takes the lane at once when free, or when every prompt held before this one is done.
    pub(super) fn take(&mut self) -> Taken {
        if self.current.is_none() {
            let active = Active::default();
            self.current = Some(active.clone());
            return Taken::Now(active);
        }
        let (go, going) = oneshot::channel();
        self.held.push_back(go);
        Taken::Held(going)
    }

    /// Called when a turn reported idle: the next held prompt takes the lane, before anyone else.
    pub(super) fn release(&mut self) {
        let ended = self.current.take();
        let next = self.held.pop_front();
        if next.is_some() {
            self.current = Some(Active::default());
        }
        if let Some(ended) = ended {
            ended.done.abort();
        }
        if let (Some(next), Some(current)) = (next, &self.current) {
            // A held prompt is always awaited: its request's task holds the receiver.
            let _gone = next.send(Ok(current.clone()));
        }
    }

    /// `session/cancel`: stops the turn and refuses every prompt held behind it.
    pub(super) fn cancel(&mut self) {
        for held in self.held.drain(..) {
            let _gone = held.send(Err(RpcError::cancelled()));
        }
        if let Some(current) = &self.current {
            current.abort.abort();
        }
    }
}
