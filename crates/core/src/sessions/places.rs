//! Places: each update of a session gets its turn and answer (`ai.localix/place`) in the order they
//! are kept. A person's message after anything else opens a turn; the first thing the agent says or
//! does after a person's message (or at the start) opens an answer; a turn's state, its usage or
//! options say only their turn. Ids come from one sequence per stream ([`PlaceIds`]), so a replay
//! and the live updates of one stream never share one, and they are unique within the stream's
//! epoch.

use localixd_contracts::meta::MetaKey;
use serde_json::{Map, Value, json};

use super::kinds::Kind;

/// The stream's one sequence of turn and answer ids, base 36 from 1: the ids' format.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PlaceIds(u64);

impl PlaceIds {
    fn next(&mut self) -> String {
        self.0 = self.0.saturating_add(1);
        base36(self.0)
    }
}

fn base36(mut number: u64) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::with_capacity(13);
    loop {
        let digit = usize::try_from(number % 36).unwrap_or(0);
        out.push(DIGITS.get(digit).copied().unwrap_or(b'0'));
        number /= 36;
        if number == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Where a run of updates stands: the turn and answer open now, and whether a person spoke last.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PlaceState {
    turn: Option<String>,
    answer: Option<String>,
    person: bool,
}

impl PlaceState {
    /// Puts the update's place in its own `_meta` (so a history page, which carries updates
    /// without their notification, keeps it) and moves past it. `note` is a `session/update`'s
    /// params.
    pub(crate) fn place(&mut self, ids: &mut PlaceIds, note: &mut Value) {
        let Some(update) = note.get_mut("update").and_then(Value::as_object_mut) else {
            return;
        };
        let kind = Kind::of_tag(update.get("sessionUpdate").and_then(Value::as_str));
        let place = self.place_of(ids, kind);
        let meta = update
            .entry("_meta")
            .or_insert_with(|| Value::Object(Map::new()));
        if !meta.is_object() {
            *meta = Value::Object(Map::new());
        }
        if let Some(meta) = meta.as_object_mut() {
            meta.insert(MetaKey::Place.as_str().to_owned(), place);
        }
    }

    fn place_of(&mut self, ids: &mut PlaceIds, kind: Kind) -> Value {
        let person = kind.by_person();
        let said = !person && kind.of_history();
        let opens = self.turn.is_none() || (person && !self.person);
        if opens {
            *self = Self {
                turn: Some(ids.next()),
                answer: None,
                person,
            };
        } else if person || said {
            self.person = person;
        }
        if said && self.answer.is_none() {
            self.answer = Some(ids.next());
        }
        if person {
            self.answer = None;
        }
        let turn = self.turn.clone().unwrap_or_default();
        match (&self.answer, said) {
            (Some(answer), true) => json!({ "turn": turn, "answer": answer }),
            (Some(_) | None, _) => json!({ "turn": turn }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(state: &mut PlaceState, ids: &mut PlaceIds, tag: &str) -> Value {
        let mut note = json!({ "sessionId": "s", "update": { "sessionUpdate": tag } });
        state.place(ids, &mut note);
        note["update"]["_meta"]["ai.localix/place"].clone()
    }

    #[test]
    fn a_persons_message_opens_a_turn_and_the_agent_opens_an_answer() {
        let (mut state, mut ids) = (PlaceState::default(), PlaceIds::default());
        assert_eq!(
            placed(&mut state, &mut ids, "user_message"),
            json!({ "turn": "1" })
        );
        assert_eq!(
            placed(&mut state, &mut ids, "user_message_chunk"),
            json!({ "turn": "1" })
        );
        assert_eq!(
            placed(&mut state, &mut ids, "agent_message_chunk"),
            json!({ "turn": "1", "answer": "2" })
        );
        assert_eq!(
            placed(&mut state, &mut ids, "state_update"),
            json!({ "turn": "1" })
        );
        assert_eq!(
            placed(&mut state, &mut ids, "tool_call_update"),
            json!({ "turn": "1", "answer": "2" })
        );
        assert_eq!(
            placed(&mut state, &mut ids, "user_message"),
            json!({ "turn": "3" })
        );
    }

    #[test]
    fn the_first_update_opens_a_turn_and_ids_are_base_36() {
        let (mut state, mut ids) = (PlaceState::default(), PlaceIds(35));
        assert_eq!(
            placed(&mut state, &mut ids, "state_update"),
            json!({ "turn": "10" })
        );
        assert_eq!(base36(0), "0");
    }

    #[test]
    fn an_update_keeps_its_own_meta_and_gains_the_place() {
        let (mut state, mut ids) = (PlaceState::default(), PlaceIds::default());
        let mut note = json!({ "update": { "sessionUpdate": "plan_update", "_meta": { "x": 1 } } });
        state.place(&mut ids, &mut note);
        assert_eq!(
            note["update"]["_meta"],
            json!({ "x": 1, "ai.localix/place": { "turn": "1", "answer": "2" } })
        );
    }
}
