//! Where each answer the sessions waited for goes: the rest of the request it was for. A store
//! that failed or a reply of the wrong kind is a bug of ours or the store's: logged by kind
//! (never what it carried, S7) and answered `-32603`.

use localixd_contracts::acp::Error;

use super::{Sessions, Wait};
use crate::World;
use crate::effect::{Level, Log};
use crate::input::StoreAnswer;
use crate::io::ReadAnswer;
use crate::machine::{Caller, Reply};

/// Who waits for an answer, when a client does.
fn caller(wait: &Wait) -> Option<Caller> {
    match wait {
        Wait::Made { from, .. }
        | Wait::Stored { from, .. }
        | Wait::Prompted { from, .. }
        | Wait::Configured { from, .. }
        | Wait::Moved { from, .. }
        | Wait::MoveSet { from, .. }
        | Wait::Deleting { from, .. }
        | Wait::Deleted { from, .. }
        | Wait::Passed { from }
        | Wait::Optioned { from, .. }
        | Wait::OptionsOf { from, .. }
        | Wait::Folder { from, .. } => Some(*from),
        Wait::Initial { making, .. } => Some(making.0),
        Wait::Found { work, .. } | Wait::Checked { work, .. } => Some(work.from()),
        Wait::Closed { from } => *from,
        Wait::Resumed { .. }
        | Wait::Remade { .. }
        | Wait::Reset { .. }
        | Wait::Written
        | Wait::Learned { .. }
        | Wait::Answer { .. }
        | Wait::Tied { .. }
        | Wait::Noted { .. }
        | Wait::Judged { .. } => None,
    }
}

/// What kind of reply came, for the log.
fn kind(reply: &Reply) -> &'static str {
    match reply {
        Reply::Rpc(Ok(_)) => "result",
        Reply::Rpc(Err(_)) => "error",
        Reply::Store(StoreAnswer::Failed(_)) => "store-failed",
        Reply::Store(_) => "store",
        Reply::Read(ReadAnswer::Folder(_)) => "folder",
        Reply::Read(ReadAnswer::Print(_)) => "print",
        Reply::Read(ReadAnswer::Files(_)) => "files",
        Reply::Read(ReadAnswer::Machine(_)) => "machine",
        Reply::Read(ReadAnswer::Harnesses(_)) => "harnesses",
        Reply::Read(ReadAnswer::HarnessChanged(_)) => "harness-changed",
        Reply::Read(ReadAnswer::RegistryAgents(_)) => "registry-agents",
        Reply::Read(ReadAnswer::Asked(_)) => "asked",
        Reply::Git(_) => "git",
    }
}

impl Sessions {
    pub(super) fn reply(&mut self, world: &mut World, wait: Wait, reply: Reply) {
        let Some((wait, reply)) = self.reply_passed(world, wait, reply) else {
            return;
        };
        match (wait, reply) {
            (wait @ Wait::Stored { .. }, Reply::Store(StoreAnswer::Id(id))) => {
                self.stored(world, wait, id);
            }
            (Wait::Found { id, work }, Reply::Store(StoreAnswer::Record(record))) => {
                self.found(world, id, *work, record);
            }
            (Wait::Resumed { id, replay }, Reply::Rpc(result)) => {
                self.resumed(world, &id, replay, result);
            }
            (
                Wait::Remade {
                    id,
                    harness,
                    replay,
                },
                Reply::Rpc(result),
            ) => self.remade(world, (&id, &harness, replay), result),
            (wait @ Wait::Reset { .. }, Reply::Rpc(result)) => self.reset(world, wait, result),
            (wait @ Wait::Prompted { .. }, Reply::Rpc(result)) => {
                self.prompted(world, wait, result);
            }
            (Wait::Closed { from }, Reply::Rpc(_)) => {
                if let Some(from) = from {
                    world.answer(from.conn, from.req, Ok(serde_json::json!({})));
                }
            }
            (Wait::Configured { from, id }, Reply::Rpc(result)) => {
                self.configured(world, from, &id, result);
            }
            (wait @ Wait::Moved { .. }, Reply::Rpc(result)) => self.moved(world, wait, result),
            (wait @ Wait::MoveSet { .. }, Reply::Rpc(result)) => self.move_set(world, wait, result),
            (Wait::Deleting { from, id }, Reply::Store(StoreAnswer::Record(record))) => {
                self.deleting(world, from, &id, record);
            }
            (wait @ Wait::Deleted { .. }, Reply::Rpc(Ok(_))) => self.deleted(world, wait),
            (Wait::Answer { ask, conn }, Reply::Rpc(result)) => {
                self.asked(world, ask, conn, result);
            }
            (Wait::Tied { number }, Reply::Rpc(result)) => {
                self.tied_answered(world, number, result);
            }
            (Wait::Written, Reply::Store(StoreAnswer::Done)) => {}
            (Wait::Folder { from, then }, Reply::Read(ReadAnswer::Folder(read))) => {
                self.foldered(world, from, *then, read);
            }
            (Wait::Noted { id, path }, Reply::Read(ReadAnswer::Print(print))) => {
                self.noted(&id, &path, print);
            }
            (Wait::Judged { id, path }, Reply::Read(ReadAnswer::Print(print))) => {
                self.judged(world, &id, &path, print);
            }
            (wait @ Wait::Checked { .. }, Reply::Read(ReadAnswer::Print(print))) => {
                self.checked(world, wait, print);
            }
            (wait, Reply::Rpc(Err(error))) => {
                if let Some(from) = caller(&wait) {
                    world.answer(from.conn, from.req, Err(error));
                }
            }
            (wait, reply) => {
                world.log(
                    Log::new(Level::Warn, "session.reply_unexpected").with("reply", kind(&reply)),
                );
                if let Some(from) = caller(&wait) {
                    world.answer(from.conn, from.req, Err(Error::internal_error()));
                }
            }
        }
    }

    /// The answers of what the sessions pass to a harness for a client (`initial.rs`,
    /// `passed.rs`, `options_of.rs`) taken here; any other handed back for [`Sessions::reply`].
    fn reply_passed(
        &mut self,
        world: &mut World,
        wait: Wait,
        reply: Reply,
    ) -> Option<(Wait, Reply)> {
        match (wait, reply) {
            (
                Wait::Made {
                    from,
                    harness,
                    cwd,
                    mcp,
                    initial,
                },
                Reply::Rpc(Ok(answer)),
            ) => {
                Self::apply_initial(world, (from, harness, cwd, mcp), answer, initial);
            }
            (Wait::Initial { making, made, rest }, Reply::Rpc(result)) => {
                Self::initial_set(world, (*making, made, rest), result);
            }
            (Wait::Passed { from }, Reply::Rpc(Ok(answer))) => {
                world.answer(from.conn, from.req, Ok(answer));
            }
            (Wait::Optioned { from, harness, cwd }, Reply::Rpc(Ok(answer))) => {
                self.optioned(world, from, (&harness, &cwd), &answer);
            }
            (Wait::Learned { harness }, Reply::Rpc(result)) => {
                self.learned(world, &harness, result);
            }
            (Wait::OptionsOf { from, id }, Reply::Store(StoreAnswer::Record(record))) => {
                self.options_of_record(world, from, &id, record);
            }
            (wait, reply) => return Some((wait, reply)),
        }
        None
    }
}
