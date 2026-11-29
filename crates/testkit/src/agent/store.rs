//! What the fake agent remembers about its sessions, as a real agent's own files would: shared
//! between its runs through a JSON file (`FAKE_AGENT_STATE`) the way a real agent's files outlive
//! its process (TypeScript `fake-state.ts`, the same file format).

use localixd_contracts::time::Timestamp;
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::rc::Rc;

/// 2026-11-22T00:00:00.000Z, from which made sessions' moments count a minute each.
const MADE_FROM_MS: u64 = 1_795_305_600_000;

/// Who said a history entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The person.
    User,
    /// The agent.
    Agent,
}

/// One entry of a session's conversation, replayed by `session/resume`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Who said it.
    pub role: Role,
    /// What was said.
    pub text: String,
    /// Its message's id; a replay makes one from its place when there is none.
    pub message_id: Option<String>,
}

/// One session of the fake agent.
#[derive(Debug, Clone, PartialEq)]
pub struct FakeSession {
    /// Its id.
    pub id: String,
    /// Its folder.
    pub cwd: String,
    /// Its title, from its first prompt.
    pub title: Option<String>,
    /// Its last activity.
    pub updated_at: String,
    /// Its model's value.
    pub model: String,
    /// Its mode's value.
    pub mode: String,
    /// The models this run offers it, all when `None`: a process started again may offer fewer.
    pub models: Option<Vec<String>>,
    /// Its boolean option, `false` when never set.
    pub think: Option<bool>,
    /// The conversation. Shared between sessions made up front with one history (the bench's),
    /// copied on the first change.
    pub history: Rc<Vec<Entry>>,
}

/// A session as the store hands it out: turns hold it after it is deleted, as the TypeScript
/// fake's turns hold their session object.
pub type Shared = Rc<RefCell<FakeSession>>;

/// The fake agent's storage.
#[derive(Debug, Default)]
pub struct FakeStore {
    prefix: String,
    next: u64,
    sessions: Vec<Shared>,
    options_asked: u64,
}

impl FakeStore {
    /// An empty store whose sessions are named `<prefix>-<n>`.
    #[must_use]
    pub fn new(prefix: &str) -> Self {
        Self {
            prefix: prefix.to_owned(),
            ..Self::default()
        }
    }

    /// Makes a session in `cwd`: the next id, a moment a minute after the last one made.
    pub fn create(&mut self, cwd: &str) -> Shared {
        self.next += 1;
        let made = MADE_FROM_MS.saturating_add(self.next.saturating_mul(60_000));
        let session = FakeSession {
            id: format!("{}-{}", self.prefix, self.next),
            cwd: cwd.to_owned(),
            title: None,
            updated_at: moment(made),
            model: "fast".into(),
            mode: "ask".into(),
            models: None,
            think: None,
            history: Rc::default(),
        };
        let session = Rc::new(RefCell::new(session));
        self.sessions.push(Rc::clone(&session));
        session
    }

    /// Every session, in the order made.
    #[must_use]
    pub fn sessions(&self) -> &[Shared] {
        &self.sessions
    }

    /// Counts a `session/options` answered.
    pub fn asked_options(&mut self) {
        self.options_asked += 1;
    }

    /// How many times `session/options` was answered, for tests of how often a harness is asked.
    #[must_use]
    pub fn options_asked(&self) -> u64 {
        self.options_asked
    }

    /// The session of `id`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<Shared> {
        self.sessions
            .iter()
            .find(|one| one.borrow().id == id)
            .cloned()
    }

    /// Forgets the session of `id`.
    pub fn delete(&mut self, id: &str) {
        self.sessions.retain(|one| one.borrow().id != id);
    }

    /// The session as `session/list` gives it.
    #[must_use]
    pub fn info(session: &FakeSession) -> Value {
        let mut info = json!({
            "sessionId": session.id,
            "cwd": session.cwd,
            "updatedAt": session.updated_at,
        });
        if let Some(title) = &session.title {
            info["title"] = title.clone().into();
        }
        info
    }

    /// The store from its file, empty when there is none.
    ///
    /// # Errors
    /// The file cannot be read, or is not a store.
    pub async fn load(path: &str, prefix: &str) -> Result<Self, String> {
        let mut store = Self::new(prefix);
        let text = match tokio::fs::read_to_string(path).await {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(store),
            Err(error) => return Err(format!("{path}: {error}")),
        };
        let saved: Value =
            serde_json::from_str(&text).map_err(|error| format!("{path}: {error}"))?;
        store.next = saved["next"].as_u64().unwrap_or(0);
        for session in saved["sessions"].as_array().into_iter().flatten() {
            let session =
                session_of(session).ok_or_else(|| format!("{path}: not a session: {session}"))?;
            store.sessions.push(Rc::new(RefCell::new(session)));
        }
        Ok(store)
    }

    /// The store as its file keeps it: written whole, so a reader never sees half of it; with
    /// `turned_only`, the sessions that have had a turn alone (`Quirk::KeepTurned`).
    #[must_use]
    pub fn text(&self, turned_only: bool) -> String {
        let sessions: Vec<Value> = self
            .sessions
            .iter()
            .map(|one| one.borrow())
            .filter(|one| !turned_only || !one.history.is_empty())
            .map(|one| saved(&one))
            .collect();
        json!({ "next": self.next, "sessions": sessions }).to_string()
    }
}

/// `millis` after the epoch as `toISOString` writes it.
#[must_use]
pub(super) fn moment(millis: u64) -> String {
    Timestamp::from_unix_millis(millis).map_or_else(String::new, |at| at.as_str().to_owned())
}

/// A session as the file keeps it.
fn saved(session: &FakeSession) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), session.id.clone().into());
    out.insert("cwd".into(), session.cwd.clone().into());
    if let Some(title) = &session.title {
        out.insert("title".into(), title.clone().into());
    }
    out.insert("updatedAt".into(), session.updated_at.clone().into());
    out.insert("model".into(), session.model.clone().into());
    out.insert("mode".into(), session.mode.clone().into());
    if let Some(models) = &session.models {
        out.insert("models".into(), json!(models));
    }
    if let Some(think) = session.think {
        out.insert("think".into(), think.into());
    }
    let history: Vec<Value> = session.history.iter().map(entry_saved).collect();
    out.insert("history".into(), history.into());
    Value::Object(out)
}

fn entry_saved(entry: &Entry) -> Value {
    let role = match entry.role {
        Role::User => "user",
        Role::Agent => "agent",
    };
    let mut out = json!({ "role": role, "text": entry.text });
    if let Some(id) = &entry.message_id {
        out["messageId"] = id.clone().into();
    }
    out
}

/// A session read back from the file.
fn session_of(value: &Value) -> Option<FakeSession> {
    let text = |key: &str| value[key].as_str().map(ToOwned::to_owned);
    let models = match value.get("models") {
        Some(Value::Array(models)) => Some(
            models
                .iter()
                .filter_map(|one| one.as_str().map(ToOwned::to_owned))
                .collect(),
        ),
        _ => None,
    };
    let mut history = Vec::new();
    for entry in value["history"].as_array().into_iter().flatten() {
        let role = match entry["role"].as_str()? {
            "user" => Role::User,
            "agent" => Role::Agent,
            _ => return None,
        };
        let text = entry["text"].as_str()?.to_owned();
        let message_id = entry["messageId"].as_str().map(ToOwned::to_owned);
        history.push(Entry {
            role,
            text,
            message_id,
        });
    }
    Some(FakeSession {
        id: text("id")?,
        cwd: text("cwd")?,
        title: text("title"),
        updated_at: text("updatedAt")?,
        model: text("model")?,
        mode: text("mode")?,
        models,
        think: value["think"].as_bool(),
        history: Rc::new(history),
    })
}
