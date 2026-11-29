//! The store on a thread of its own (async-spawn-blocking): SQLite is synchronous, so its one
//! connection lives off the async threads, takes the core's calls in order from a bounded
//! channel, and sends each answer to the shell's mailbox.

use localixd_contracts::frame::AskId;
use localixd_core::{Input, StoreAnswer, StoreCall};
use localixd_store::SqliteStore;
use tokio::sync::mpsc;

use crate::adapters::Mailbox;
use crate::shell::Mail;

/// How many calls wait for the store before the shell waits to send another.
const QUEUE: usize = 256;

/// The store's end the executor sends to.
#[derive(Debug)]
pub struct StoreLink(mpsc::Sender<(AskId, StoreCall)>);

impl StoreLink {
    /// Starts the store's thread over `store`, answering into `mailbox`.
    #[must_use]
    pub fn start(mut store: SqliteStore, mailbox: Mailbox) -> Self {
        let (send, mut calls) = mpsc::channel::<(AskId, StoreCall)>(QUEUE);
        tokio::task::spawn_blocking(move || {
            while let Some((ask, call)) = calls.blocking_recv() {
                let answer = answer(&mut store, call);
                if mailbox
                    .blocking_send(Mail::Input(Input::Store(ask, answer)))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self(send)
    }

    /// Hands the store one call; a store gone answers nothing, and the shell is ending then.
    pub async fn call(&self, ask: AskId, call: StoreCall) {
        drop(self.0.send((ask, call)).await);
    }
}

/// One call carried out.
fn answer(store: &mut SqliteStore, call: StoreCall) -> StoreAnswer {
    let answered = match call {
        StoreCall::IdFor {
            harness,
            harness_session,
            cwd,
        } => store
            .id_for(&harness, &harness_session, &cwd)
            .map(StoreAnswer::Id),
        StoreCall::Get(id) => store.get(&id).map(StoreAnswer::Record),
        StoreCall::Find {
            harness,
            harness_session,
        } => store
            .find(&harness, &harness_session)
            .map(StoreAnswer::Found),
        StoreCall::Rebind {
            id,
            harness,
            harness_session,
        } => store
            .rebind(&id, &harness, &harness_session)
            .map(|()| StoreAnswer::Done),
        StoreCall::Remove(id) => store.remove(&id).map(|()| StoreAnswer::Done),
        StoreCall::Rename { id, title } => store.rename(&id, &title).map(|()| StoreAnswer::Done),
        StoreCall::Facts(harness) => store
            .facts(&harness)
            .map(|facts| StoreAnswer::Facts(Box::new(facts))),
        StoreCall::SaveFacts { harness, change } => store
            .save_facts(&harness, &change)
            .map(|()| StoreAnswer::Done),
        StoreCall::Records(keys) => store.records(&keys).map(StoreAnswer::Records),
        StoreCall::Keep(id) => store.keep(&id).map(|()| StoreAnswer::Done),
    };
    answered.unwrap_or_else(|error| StoreAnswer::Failed(error.to_string()))
}
