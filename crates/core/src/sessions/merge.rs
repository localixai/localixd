//! Chunk merge: adjacent text chunks of one message (same kind, same `messageId`, plain text, no
//! `_meta`) arriving within [`MERGE_MS`] go as one update. Anything else first sends what waits, so
//! nothing is ever reordered. One due moment at most per session, armed when a chunk starts waiting
//! and disarmed when it goes (E5): the merger only says so, the machine arms it.

use localixd_contracts::time::Now;
use serde_json::Value;

use super::kinds::Kind;

/// How long text chunks of one message may wait to go as one: under a frame at 60 Hz, so a
/// person sees no delay, while a harness that sends a word at a time sends a few updates a frame.
pub(crate) const MERGE_MS: u64 = 12;

/// What a chunk merges by: its kind and its message.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    /// The session the chunk is of: a subagent's goes on the parent's stream under its own.
    session: Option<String>,
    kind: Kind,
    message: Option<String>,
}

/// The chunk waiting, with when it was first seen (`at`, wall milliseconds) and when it must go.
#[derive(Debug, Clone, PartialEq)]
struct Pending {
    note: Value,
    at: u64,
    key: Key,
    due: Now,
}

/// One session's merger.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Merger {
    pending: Option<Pending>,
}

/// What an offer asks of the machine: these updates go now, in order; and the merger's due
/// moment, if a chunk now waits.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Offered {
    /// Updates to publish now, each with when it was first seen.
    pub(crate) out: Vec<(Value, u64)>,
    /// When the chunk now waiting must go; none when none waits.
    pub(crate) due: Option<Now>,
}

/// The key a plain text chunk merges by, or none for an update merging could change.
fn key_of(note: &Value) -> Option<Key> {
    let update = note.get("update")?;
    let kind = Kind::of(update);
    if !kind.text_chunk() || note.get("_meta").is_some() || update.get("_meta").is_some() {
        return None;
    }
    let content = update.get("content")?.as_object()?;
    let plain = content.keys().all(|key| key == "type" || key == "text");
    let text = content.get("type").and_then(Value::as_str) == Some("text")
        && content.get("text").is_some_and(Value::is_string);
    (plain && text).then(|| Key {
        session: note
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_owned),
        kind,
        message: update
            .get("messageId")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

impl Merger {
    /// Offers an update seen at `at` (wall milliseconds) at `now`; `ms` 0 sends each as it comes.
    pub(crate) fn offer(&mut self, note: Value, at: u64, now: Now, ms: u64) -> Offered {
        let key = if ms > 0 { key_of(&note) } else { None };
        if let (Some(key), Some(pending)) = (&key, self.pending.as_mut())
            && pending.key == *key
        {
            append(&mut pending.note, &note);
            return Offered {
                out: Vec::new(),
                due: Some(pending.due),
            };
        }
        let mut out = self.flush();
        match key {
            None => {
                out.push((note, at));
                Offered { out, due: None }
            }
            Some(key) => {
                let due = Now::from_millis(now.as_millis().saturating_add(ms));
                self.pending = Some(Pending { note, at, key, due });
                Offered {
                    out,
                    due: Some(due),
                }
            }
        }
    }

    /// What waits, to go now: before anything that must follow it (a question, a turn's end).
    pub(crate) fn flush(&mut self) -> Vec<(Value, u64)> {
        self.pending
            .take()
            .map_or_default(|pending| vec![(pending.note, pending.at)])
    }

    /// When the chunk waiting must go, if one waits.
    pub(crate) fn due(&self) -> Option<Now> {
        self.pending.as_ref().map(|pending| pending.due)
    }
}

/// `note` with the text of `next` (a chunk of the same message) after its own.
fn append(note: &mut Value, next: &Value) {
    let more = next
        .pointer("/update/content/text")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if let Some(Value::String(text)) = note.pointer_mut("/update/content/text") {
        text.push_str(more);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chunk(kind: &str, message: &str, text: &str) -> Value {
        json!({ "sessionId": "s", "update": { "sessionUpdate": kind, "messageId": message, "content": { "type": "text", "text": text } } })
    }

    const NOW: Now = Now::from_millis(100);

    #[test]
    fn chunks_of_one_message_go_as_one_after_the_wait() {
        let mut merger = Merger::default();
        let first = merger.offer(chunk("agent_message_chunk", "m", "Hel"), 1, NOW, 12);
        assert_eq!(
            first,
            Offered {
                out: vec![],
                due: Some(Now::from_millis(112))
            }
        );
        let second = merger.offer(chunk("agent_message_chunk", "m", "lo"), 2, NOW, 12);
        assert_eq!(second.out, Vec::new());
        let sent = merger.flush();
        assert_eq!(sent, vec![(chunk("agent_message_chunk", "m", "Hello"), 1)]);
        assert_eq!(merger.due(), None);
    }

    #[test]
    fn anything_else_sends_what_waits_first_so_nothing_is_reordered() {
        let mut merger = Merger::default();
        merger.offer(chunk("agent_message_chunk", "m", "a"), 1, NOW, 12);
        let other = merger.offer(chunk("agent_thought_chunk", "m", "t"), 2, NOW, 12);
        assert_eq!(other.out, vec![(chunk("agent_message_chunk", "m", "a"), 1)]);
        let tool = json!({ "sessionId": "s", "update": { "sessionUpdate": "tool_call_update", "toolCallId": "t" } });
        let after = merger.offer(tool.clone(), 3, NOW, 12);
        assert_eq!(
            after.out,
            vec![(chunk("agent_thought_chunk", "m", "t"), 2), (tool, 3)]
        );
        assert_eq!(after.due, None);
    }

    #[test]
    fn a_chunk_with_meta_or_more_than_text_or_another_message_is_not_merged() {
        let mut merger = Merger::default();
        merger.offer(chunk("agent_message_chunk", "m", "a"), 1, NOW, 12);
        let other_message = merger.offer(chunk("agent_message_chunk", "n", "b"), 2, NOW, 12);
        assert_eq!(other_message.out.len(), 1);
        let mut meta = chunk("agent_message_chunk", "n", "c");
        meta["update"]["_meta"] = json!({ "x": 1 });
        assert_eq!(merger.offer(meta, 3, NOW, 12).out.len(), 2);
        let mut image = chunk("agent_message_chunk", "n", "d");
        image["update"]["content"]["annotations"] = json!({});
        assert_eq!(merger.offer(image, 4, NOW, 12).out.len(), 1);
        assert_eq!(
            merger
                .offer(chunk("agent_message_chunk", "n", "e"), 5, NOW, 0)
                .out
                .len(),
            1
        );
    }
}
