//! The list's two requests: a page of `session/list` from memory, no harness asked and none waited
//! for, and what a client that comes back missed.

use localixd_contracts::acp::{Error, ListSessionsRequest};
use localixd_contracts::ext::sessions::{SessionEntry, SessionsSinceParams, SessionsSinceResult};
use localixd_contracts::meta::{ListMeta, MetaKey};
use localixd_contracts::wire::{Meta, True};
use serde::Serialize;

use super::listing::{LIST_PAGE, decode, page_of, under_folder};
use super::tell::{listed, may_list};
use super::{Index, changes::Where};
use crate::World;
use crate::machine::Caller;

/// `session/list`'s answer.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    sessions: Vec<SessionEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
    #[serde(rename = "_meta")]
    meta: Meta,
}

impl Index {
    /// One page of `session/list`, from memory. Each harness the device may list and not read
    /// yet is read now, unless it cannot run, its sessions told as they come; the page names it
    /// `pending`.
    pub(crate) fn list(&mut self, world: &mut World, from: Caller, asked: &ListSessionsRequest) {
        let Some(grant) = world
            .peers()
            .get(from.conn)
            .map(|peer| peer.grant().clone())
        else {
            return;
        };
        let after = match asked.cursor.as_ref().map(|cursor| decode(&cursor.0)) {
            Some(Err(error)) => return world.answer(from.conn, from.req, Err(error)),
            Some(Ok(key)) => Some(key),
            None => None,
        };
        let harnesses = listed(world, &grant);
        for harness in self.readable(world, &grant) {
            self.need(world, &harness);
        }
        let cwd = asked
            .cwd
            .as_ref()
            .map(|cwd| cwd.0.to_string_lossy().into_owned());
        let rows = self.rows.after(after.as_ref()).filter(|(_, row)| {
            harnesses.contains(&row.harness)
                && cwd.as_deref().is_none_or(|cwd| under_folder(&row.cwd, cwd))
                && may_list(&grant, Some(&row.cwd), &row.harness)
        });
        let (page, next_cursor) = page_of(rows, LIST_PAGE);
        let sessions = page.into_iter().map(|row| self.entry(world, row)).collect();
        let pending = self.pending_of(world, &grant);
        let list = ListMeta {
            cursor: self.changes(world).cursor(),
            partial: (!pending.is_empty()).then_some(True),
            pending: (!pending.is_empty()).then_some(pending),
        };
        let answer = world.serialized(&list).map(|list| Listed {
            sessions,
            next_cursor,
            meta: Meta::from_iter([(MetaKey::List.as_str().to_owned(), list)]),
        });
        match answer {
            Ok(listed) => world.answer_with(from.conn, from.req, &listed),
            Err(error) => world.answer(from.conn, from.req, Err::<_, Error>(error)),
        }
    }

    /// `_ai.localix/sessions/since`: what this device missed after its cursor, and which of its
    /// harnesses are still read for the first time (each not read yet is read now, as a list
    /// would).
    pub(crate) fn since(&mut self, world: &mut World, from: Caller, asked: &SessionsSinceParams) {
        let Some(grant) = world
            .peers()
            .get(from.conn)
            .map(|peer| peer.grant().clone())
        else {
            return;
        };
        for harness in self.readable(world, &grant) {
            self.need(world, &harness);
        }
        let pending = self.pending_of(world, &grant);
        let may = |at: &Where| may_list(&grant, Some(&at.folder), &at.harness);
        let since = self.changes(world).since(&asked.cursor, may);
        let result = SessionsSinceResult {
            changes: since.changes,
            cursor: since.cursor,
            reset: since.reset.then_some(True),
            pending: (!pending.is_empty()).then_some(pending),
            meta: None,
        };
        world.answer_with(from.conn, from.req, &result);
    }
}
