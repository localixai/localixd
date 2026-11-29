//! `_ai.localix/session/rename`: the title a person gives a session, kept by the store over any
//! title its harness gives (D5: titles are among the little the daemon stores). The record is read
//! first, so a session the daemon does not know is `-32002`; once the store has kept the title, the
//! list tells it (`_ai.localix/sessions/changed`), the asker is answered, and the sessions tell
//! the session's watchers after the step (`Event::Renamed`, a `session_info_update`).

use localixd_contracts::acp::Error;
use localixd_contracts::ext::sessions::SessionRenameParams;
use localixd_contracts::ids::SessionId;
use serde_json::json;

use super::{Event, Index, Waiting};
use crate::World;
use crate::effect::StoreCall;
use crate::input::StoreAnswer;
use crate::machine::{self, Caller};

/// The method, as the list's family claims it.
pub(super) const RENAME: &str = "_ai.localix/session/rename";

impl Index {
    /// The record of the session asked for is read before anything is kept.
    pub(super) fn rename(world: &mut World, from: Caller, asked: &SessionRenameParams) {
        let id = asked.session_id.clone();
        let title = asked.title.as_str().to_owned();
        let waiting = machine::Waiting::Index(Waiting::Renaming { from, id, title });
        world.store(StoreCall::Get(asked.session_id.clone()), waiting);
    }

    /// The store's record: a session it knows has its title kept; one it does not is `-32002`.
    pub(super) fn rename_found(
        world: &mut World,
        (from, id, title): (Caller, SessionId, String),
        answer: StoreAnswer,
    ) {
        match answer {
            StoreAnswer::Record(Some(_)) => {
                let call = StoreCall::Rename {
                    id: id.clone(),
                    title: title.clone(),
                };
                let waiting = machine::Waiting::Index(Waiting::Renamed { from, id, title });
                world.store(call, waiting);
            }
            StoreAnswer::Record(None) => {
                let error = Error::session_not_found(id.as_str().to_owned());
                world.answer(from.conn, from.req, Err(error));
            }
            other @ (StoreAnswer::Id(_)
            | StoreAnswer::Found(_)
            | StoreAnswer::Facts(_)
            | StoreAnswer::Done
            | StoreAnswer::Failed(_)
            | StoreAnswer::Records(_)) => Self::store_failed(world, from, &other),
        }
    }

    /// The title is kept: the list hears it and the asker is answered; the session's watchers
    /// hear it from the event.
    pub(super) fn renamed(
        &mut self,
        world: &mut World,
        (from, id, title): (Caller, SessionId, String),
        answer: &StoreAnswer,
    ) {
        if *answer != StoreAnswer::Done {
            return Self::store_failed(world, from, answer);
        }
        let kept = title.clone();
        self.restamp(world, &id, |row| row.person_title = Some(kept));
        world.emit(machine::Event::Index(Event::Renamed { session: id, title }));
        world.answer(from.conn, from.req, Ok(json!({})));
    }

    /// The store refused or answered something else: `-32603`, what it said kept for the log.
    fn store_failed(world: &mut World, from: Caller, answer: &StoreAnswer) {
        let said = if let StoreAnswer::Failed(why) = answer {
            why.clone()
        } else {
            "an answer of another kind".to_owned()
        };
        world.log(
            crate::Log::new(crate::Level::Warn, "index.rename_failed").with("error", said.as_str()),
        );
        let error =
            Error::internal_error().data(json!({ "details": "the store did not keep the title" }));
        world.answer(from.conn, from.req, Err(error));
    }
}
