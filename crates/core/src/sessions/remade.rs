//! A session with no turn made anew in its harness (D5: sessions stay with the agents). The agents
//! keep a session only once it has a message, so one that never had a turn holds nothing there: a
//! harness started again (a new daemon on the same folder, its own process ended) no longer finds
//! it. Nothing is lost, so the session is not refused: the harness is asked for a session in the
//! same folder with the same MCP servers, each option it had (as this run last saw it, else as
//! the harness last reported it, `Boot::facts`) is set again where the new session still offers its
//! value, the id map points at the new session (`StoreCall::Rebind`), and what waited for the
//! opening goes on as after any resume. A session its harness keeps (`Live::kept`: it had a turn,
//! or the harness listed it) that is not found stays the harness's error (`replay.rs`).

use localixd_contracts::acp::Error;
use localixd_contracts::ids::{HarnessId, SessionId};
use serde_json::{Value, json};

use super::{Event, Sessions, Wait, Waiting};
use crate::World;
use crate::effect::{Level, Log, StoreCall};
use crate::machine;

/// One option to set again: its id, the value's type (`id` or `boolean`) and the value.
pub(super) type Reset = (Value, &'static str, Value);

impl Sessions {
    /// The harness did not open a session it never kept: it is asked for a new one in the same
    /// folder, with the MCP servers the opening named.
    pub(super) fn remake(&mut self, world: &mut World, id: &SessionId, replay: bool) {
        let Some(live) = self.live.get(id) else {
            return;
        };
        let mcp = live.mcp_servers.clone().unwrap_or_else(|| json!([]));
        let params = json!({ "cwd": live.cwd, "mcpServers": mcp });
        let harness = live.harness.clone();
        let waiting = Wait::Remade {
            id: id.clone(),
            harness: harness.clone(),
            replay,
        };
        let waiting = machine::Waiting::Sessions(Waiting(waiting));
        if let Err(error) = world.ask_harness(&harness, "session/new", params, waiting) {
            self.not_opened(world, id, replay, error);
        }
    }

    /// The harness made the session anew: the id map and the list point at it, and the options
    /// it had are set again, one at a time.
    pub(super) fn remade(
        &mut self,
        world: &mut World,
        (id, harness, replay): (&SessionId, &HarnessId, bool),
        result: Result<Value, Error>,
    ) {
        let made = result.and_then(|answer| match answer["sessionId"].as_str() {
            Some(theirs) => Ok((theirs.to_owned(), answer)),
            None => Err(Error::internal_error().data("the harness gave no session id")),
        });
        let (theirs, made) = match made {
            Ok(made) => made,
            Err(error) => return self.not_opened(world, id, replay, error),
        };
        let Some(mut live) = self.live.remove(id) else {
            // Deleted meanwhile: the new session is not kept either.
            return super::moves::close_in(world, harness, &theirs);
        };
        let had = if live.options.is_empty() {
            self.learned.get(harness).cloned().unwrap_or_default()
        } else {
            live.options.clone()
        };
        theirs.clone_into(&mut live.harness_session);
        let cwd = live.cwd.clone();
        self.live.add(id.clone(), live);
        world.log(Log::new(Level::Info, "session.remade").with("harness", harness.as_str()));
        let rebind = StoreCall::Rebind {
            id: id.clone(),
            harness: harness.clone(),
            harness_session: theirs.clone(),
        };
        world.store(rebind, machine::Waiting::Sessions(Waiting(Wait::Written)));
        world.emit(machine::Event::Sessions(Event::Created {
            session: id.clone(),
            harness: harness.clone(),
            harness_session: theirs,
            cwd,
        }));
        let resets = resets(&had, &made["configOptions"]);
        self.reapply(world, (id, replay), made, resets);
    }

    /// Sets the next option again, or, with none left, opens the session with the options that
    /// resulted.
    pub(super) fn reapply(
        &mut self,
        world: &mut World,
        (id, replay): (&SessionId, bool),
        made: Value,
        mut resets: Vec<Reset>,
    ) {
        let Some((config, kind, value)) = resets.pop() else {
            return self.opened_with(world, id, replay, &made);
        };
        let Some(live) = self.live.get(id) else {
            return;
        };
        let params = json!({ "sessionId": live.harness_session, "configId": config, "type": kind, "value": value });
        let harness = live.harness.clone();
        let waiting = Wait::Reset {
            id: id.clone(),
            replay,
            made: made.clone(),
            resets: resets.clone(),
        };
        let waiting = machine::Waiting::Sessions(Waiting(waiting));
        if world
            .ask_harness(&harness, "session/set_config_option", params, waiting)
            .is_err()
        {
            self.reapply(world, (id, replay), made, resets);
        }
    }

    /// The harness set an option again, or refused it: the option stays as the new session has it
    /// and the next one is set.
    pub(super) fn reset(&mut self, world: &mut World, wait: Wait, result: Result<Value, Error>) {
        let Wait::Reset {
            id,
            replay,
            mut made,
            resets,
        } = wait
        else {
            return;
        };
        match result {
            Ok(set) => {
                if let Some(options) = set.get("configOptions") {
                    made["configOptions"] = options.clone();
                }
            }
            Err(error) => world.log(
                Log::new(Level::Debug, "session.remade_option_refused")
                    .with("code", i32::from(error.code)),
            ),
        }
        self.reapply(world, (&id, replay), made, resets);
    }
}

/// The options to set again in a session made anew: each select or boolean `had` whose value
/// differs from the new session's and which the new session offers, in reverse order (popped).
pub(super) fn resets(had: &[Value], made: &Value) -> Vec<Reset> {
    let made = made.as_array().map_or(&[][..], Vec::as_slice);
    let mut out: Vec<Reset> = had
        .iter()
        .filter_map(|old| {
            let now = made
                .iter()
                .find(|option| option["configId"] == old["configId"])?;
            let value = &old["currentValue"];
            if now["currentValue"] == *value || now["type"] != old["type"] {
                return None;
            }
            let kind = match now["type"].as_str()? {
                "select" if offered(now, value) => "id",
                "boolean" if value.is_boolean() => "boolean",
                _ => return None,
            };
            Some((old["configId"].clone(), kind, value.clone()))
        })
        .collect();
    out.reverse();
    out
}

/// Whether a select offers `value`, its choices flat or in groups.
pub(super) fn offered(select: &Value, value: &Value) -> bool {
    choices(select).any(|choice| choice["value"] == *value)
}

/// The values a select offers, in order, its groups flattened.
pub(super) fn values(select: &Value) -> Vec<Value> {
    choices(select)
        .map(|choice| choice["value"].clone())
        .collect()
}

/// A select's choices, its groups flattened.
fn choices(select: &Value) -> impl Iterator<Item = &Value> {
    select["options"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| match entry["options"].as_array() {
            Some(group) => group.iter().collect::<Vec<_>>(),
            None => vec![entry],
        })
}
