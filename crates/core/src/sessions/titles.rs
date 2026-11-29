//! A person's title over the harness's: a session renamed (`_ai.localix/session/rename`, kept by
//! the store and told to the list first) is told to every watcher as a `session_info_update`, and
//! a title its harness gives later reaches the watchers as the person's (D5: the daemon keeps the
//! titles people gave). The harness's own title is still kept, for the list beneath the person's.

use localixd_contracts::ids::SessionId;
use serde_json::{Value, json};

use super::Sessions;
use crate::World;

impl Sessions {
    /// A session was renamed: a live one's watchers hear the title now; one not live hears it
    /// from its record when it opens.
    pub(super) fn renamed(&mut self, world: &mut World, id: &SessionId, title: &str) {
        let Some(live) = self.live.get_mut(id) else {
            return;
        };
        live.person_title = Some(title.to_owned());
        let update = json!({ "sessionUpdate": "session_info_update", "title": title });
        self.broadcast(world, id, update, None);
    }

    /// A `session_info_update` of the harness as the watchers see it: its title the person's,
    /// when they gave one.
    pub(super) fn person_title(&self, id: &SessionId, update: &mut Value) {
        let given = self
            .live
            .get(id)
            .and_then(|live| live.person_title.as_deref());
        if let (Some(title), Some(said)) = (given, update.get_mut("title"))
            && said.is_string()
        {
            *said = title.into();
        }
    }
}
