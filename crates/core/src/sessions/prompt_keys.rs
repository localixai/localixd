//! Prompts by their `idempotencyKey` (ACP v2), per session: a prompt sent again with a key already
//! taken is not put to the harness again; it is answered as the first was (the same `messageId`),
//! or waits for that answer. A prompt the harness refused leaves no key. And the echoes: the
//! person's message a harness reports for a keyed prompt carries that key (`ai.localix/prompt`),
//! whatever words it comes back in.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::acp::Error;
use localixd_contracts::ids::SessionId;
use localixd_contracts::meta::MetaKey;
use serde_json::{Map, Value, json};

use super::kinds::Kind;
use super::lru::Lru;
use crate::machine::Caller;

/// The most resend keys kept, per session and sessions with keys: a client that did not hear
/// its answer sends again within seconds, so the most recent are the ones that matter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyLimits {
    pub(crate) per_session: usize,
    pub(crate) sessions: usize,
}

/// The bounds: 256 keys a session, 1,024 sessions (S6).
pub(crate) const PROMPT_KEYS: KeyLimits = KeyLimits {
    per_session: 256,
    sessions: 1024,
};

/// What a prompt with a key does.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Once {
    /// It is the first: put it to the harness.
    Put,
    /// The first is with the harness: this one is answered with it.
    Wait,
    /// The first was answered so.
    Answered(Value),
}

#[derive(Debug, Clone, PartialEq)]
enum Keyed {
    InFlight,
    Done(Value),
}

/// One session's prompts with keys on their way to its harness, and the messages they made.
#[derive(Debug, Clone, Default)]
struct Echoes {
    /// Keys of prompts the harness holds whose message it has not reported yet, oldest first.
    taking: Vec<String>,
    /// The key of each message a keyed prompt made, the most recent kept.
    by_message: Lru<String, String>,
    /// Messages the daemon said for the harness, which had not reported them.
    said: BTreeSet<String>,
}

impl Echoes {
    fn bind(&mut self, message: String, key: String, most: usize) {
        self.by_message.put(message, key);
        for (gone, _) in self.by_message.bound(most) {
            self.said.remove(&gone);
        }
    }
}

/// Every session's keys and echoes.
#[derive(Debug, Clone)]
pub(crate) struct PromptKeys {
    limits: KeyLimits,
    by_session: Lru<SessionId, Lru<String, Keyed>>,
    waiting: BTreeMap<(SessionId, String), Vec<Caller>>,
    echoes: Lru<SessionId, Echoes>,
}

impl Default for PromptKeys {
    fn default() -> Self {
        Self::new(PROMPT_KEYS)
    }
}

impl PromptKeys {
    pub(crate) fn new(limits: KeyLimits) -> Self {
        Self {
            limits,
            by_session: Lru::default(),
            waiting: BTreeMap::new(),
            echoes: Lru::default(),
        }
    }

    /// A prompt with `key` from `from`: put, waiting for the first, or answered as it was.
    pub(crate) fn once(&mut self, session: &SessionId, key: &str, from: Caller) -> Once {
        if !self.by_session.touch(session) {
            self.by_session.put(session.clone(), Lru::default());
            self.by_session.bound(self.limits.sessions);
        }
        let Some(keys) = self.by_session.get_mut(session) else {
            return Once::Put;
        };
        match keys.get(&key.to_owned()) {
            Some(Keyed::Done(answer)) => Once::Answered(answer.clone()),
            Some(Keyed::InFlight) => {
                self.waiting
                    .entry((session.clone(), key.to_owned()))
                    .or_default()
                    .push(from);
                Once::Wait
            }
            None => {
                keys.put(key.to_owned(), Keyed::InFlight);
                keys.bound(self.limits.per_session);
                Once::Put
            }
        }
    }

    /// The first prompt with `key` was answered: kept when taken, forgotten when refused; who
    /// waited for it, to be answered the same.
    pub(crate) fn answered(
        &mut self,
        session: &SessionId,
        key: &str,
        result: &Result<Value, Error>,
    ) -> Vec<Caller> {
        if let Some(keys) = self.by_session.get_mut(session)
            && keys.get(&key.to_owned()) == Some(&Keyed::InFlight)
        {
            match result {
                Ok(answer) => keys.put(key.to_owned(), Keyed::Done(answer.clone())),
                Err(_) => {
                    keys.remove(&key.to_owned());
                }
            }
        }
        self.waiting
            .remove(&(session.clone(), key.to_owned()))
            .unwrap_or_default()
    }

    /// Forgets a session deleted.
    pub(crate) fn forget(&mut self, session: &SessionId) {
        self.by_session.remove(session);
        self.echoes.remove(session);
    }

    fn echoes_of(&mut self, session: &SessionId) -> Option<&mut Echoes> {
        if !self.echoes.contains(session) {
            self.echoes.put(session.clone(), Echoes::default());
            self.echoes.bound(self.limits.sessions);
        }
        self.echoes.get_mut(session)
    }

    /// The prompt with this key is with the harness now: the next new message it reports is its.
    pub(crate) fn taking(&mut self, session: &SessionId, key: &str) {
        if let Some(echoes) = self.echoes_of(session) {
            echoes.taking.push(key.to_owned());
        }
    }

    /// The harness took the prompt as `message`: that message is the key's. Whether the
    /// harness reported it already; when not, the daemon says it, and what the harness reports
    /// of it later is not sent again.
    pub(crate) fn took(&mut self, session: &SessionId, key: &str, message: &str) -> bool {
        let most = self.limits.per_session;
        let Some(echoes) = self.echoes_of(session) else {
            return false;
        };
        let before = echoes.by_message.get(&message.to_owned()).cloned();
        // An echo bound to another prompt in flight was that one's: it waits for its own again.
        if let Some(other) = before.as_ref().filter(|other| *other != key) {
            echoes.taking.insert(0, other.clone());
        }
        echoes.taking.retain(|one| one != key);
        echoes.bind(message.to_owned(), key.to_owned(), most);
        if before.as_deref() == Some(key) {
            return true;
        }
        echoes.said.insert(message.to_owned());
        false
    }

    /// A person's message the harness reports that the daemon said for it already.
    pub(crate) fn said_by_daemon(&self, session: &SessionId, update: &Value) -> bool {
        if !Kind::of(update).by_person() {
            return false;
        }
        let message = update.get("messageId").and_then(Value::as_str);
        message.is_some_and(|message| {
            self.echoes
                .get(session)
                .is_some_and(|echoes| echoes.said.contains(message))
        })
    }

    /// The harness refused the prompt: it reports no message.
    pub(crate) fn dropped(&mut self, session: &SessionId, key: &str) {
        if let Some(echoes) = self.echoes.get_mut(session) {
            echoes.taking.retain(|one| one != key);
        }
    }

    /// A person's message a harness reports, given the key of the prompt it reports under
    /// `ai.localix/prompt`; a message no keyed prompt made goes as it came.
    pub(crate) fn echo(&mut self, session: &SessionId, update: &mut Value) {
        if !Kind::of(update).by_person() {
            return;
        }
        let most = self.limits.per_session;
        let Some(message) = update.get("messageId").and_then(Value::as_str) else {
            return;
        };
        let message = message.to_owned();
        let Some(echoes) = self.echoes.get_mut(session) else {
            return;
        };
        let key = match echoes.by_message.get(&message) {
            Some(key) => key.clone(),
            None if echoes.taking.is_empty() => return,
            None => {
                let key = echoes.taking.remove(0);
                echoes.bind(message, key.clone(), most);
                key
            }
        };
        stamp(update, &key);
    }
}

/// `ai.localix/prompt` `{ idempotencyKey }` in the update's own `_meta`.
pub(crate) fn stamp(update: &mut Value, key: &str) {
    let Some(fields) = update.as_object_mut() else {
        return;
    };
    let meta = fields
        .entry("_meta")
        .or_insert_with(|| Value::Object(Map::new()));
    if let Some(meta) = meta.as_object_mut() {
        meta.insert(
            MetaKey::Prompt.as_str().to_owned(),
            json!({ "idempotencyKey": key }),
        );
    }
}

#[cfg(test)]
#[path = "prompt_keys_tests.rs"]
mod tests;
