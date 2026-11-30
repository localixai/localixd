//! The fake harness's own sessions, as a real harness keeps them in its files: made by the
//! daemon's `session/new`, or outside it (the harness's own command line) by [`FakeSessions::outside`],
//! listed newest first two to a page as the Bun test kit's fake agent lists them, so a read of
//! the whole list takes several pages. One the daemon's `session/new` made is kept, and listed,
//! from its first prompt only ([`FakeSessions::new_unprompted`]), as a real harness keeps nothing
//! of a session never prompted.

use localixd_contracts::time::Timestamp;
use serde_json::{Value, json};

use crate::Rng;
use crate::boot::WALL_MS;

/// How many sessions one page of the fake's `session/list` holds (Bun `fake-agent.ts`).
const PAGE: usize = 2;

/// One session of the fake harness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeSession {
    /// Its id in the harness.
    pub id: String,
    /// Its folder.
    pub cwd: String,
    /// Its title, when one was given outside.
    pub title: Option<String>,
    /// Its last activity.
    pub updated_at: String,
}

/// What the fake harness keeps.
#[derive(Debug, Default, Clone)]
pub struct FakeSessions {
    sessions: Vec<FakeSession>,
    /// Made by `session/new` and never prompted: kept nowhere, listed by no `session/list`.
    unprompted: Vec<FakeSession>,
    made: u64,
    outside: u64,
    tick: u64,
}

impl FakeSessions {
    /// Every session it has, in no order.
    #[must_use]
    pub fn all(&self) -> &[FakeSession] {
        &self.sessions
    }

    /// A moment later than every one before: one second per change, from the run's wall clock.
    fn stamp(&mut self) -> String {
        self.tick += 1;
        let at = Timestamp::from_unix_millis(WALL_MS + self.tick * 1000);
        at.map_or_else(String::new, String::from)
    }

    /// `session/new` in `cwd`: its id, `h-<nnnn>`, all of one width so no id is the start of
    /// another (the list finds a session's file by its id in the file's name, as Bun does).
    pub fn new_session(&mut self, cwd: &str) -> String {
        self.made += 1;
        let id = format!("h-{:04}", self.made);
        let updated_at = self.stamp();
        self.sessions.push(FakeSession {
            id: id.clone(),
            cwd: cwd.to_owned(),
            title: None,
            updated_at,
        });
        id
    }

    /// `session/new` through the daemon: as [`FakeSessions::new_session`], but kept (and listed)
    /// only from its first prompt ([`FakeSessions::prompted`]).
    pub fn new_unprompted(&mut self, cwd: &str) -> String {
        let id = self.new_session(cwd);
        if let Some(made) = self.sessions.pop() {
            self.unprompted.push(made);
        }
        id
    }

    /// A prompt in the session: one never prompted is kept from now on, at a later moment.
    pub fn prompted(&mut self, id: &str) {
        let Some(at) = self.unprompted.iter().position(|session| session.id == id) else {
            return;
        };
        let mut session = self.unprompted.remove(at);
        session.updated_at = self.stamp();
        self.sessions.push(session);
    }

    /// The session continued outside: a new title and a later moment.
    pub fn continued(&mut self, id: &str, title: &str) {
        let updated_at = self.stamp();
        if let Some(session) = self.sessions.iter_mut().find(|session| session.id == id) {
            session.title = Some(title.to_owned());
            session.updated_at = updated_at;
        }
    }

    /// The session deleted outside.
    pub fn deleted(&mut self, id: &str) {
        self.sessions.retain(|session| session.id != id);
    }

    /// The `session/list` page after `cursor` (a place in the list, as the fake gives it).
    #[must_use]
    pub fn page(&self, params: &Value) -> Value {
        let mut sorted: Vec<&FakeSession> = self.sessions.iter().collect();
        sorted.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        let start = params["cursor"]
            .as_str()
            .and_then(|cursor| cursor.parse::<usize>().ok())
            .unwrap_or(0);
        let page: Vec<Value> = sorted
            .iter()
            .skip(start)
            .take(PAGE)
            .map(|session| {
                let mut info = json!({
                    "sessionId": session.id,
                    "cwd": session.cwd,
                    "updatedAt": session.updated_at,
                });
                if let Some(title) = &session.title {
                    info["title"] = json!(title);
                }
                info
            })
            .collect();
        let next = (start + PAGE < sorted.len()).then(|| (start + PAGE).to_string());
        json!({ "sessions": page, "nextCursor": next })
    }

    /// Something done outside the daemon, as the seed picks: a session made, one continued (its
    /// title and moment moved), or one deleted. The names of the files it wrote.
    pub fn outside(&mut self, rng: &mut Rng) -> Vec<String> {
        let pick = rng.below(4);
        if pick == 0 || self.sessions.is_empty() {
            self.outside += 1;
            let id = format!("o-{:04}", self.outside);
            let updated_at = self.stamp();
            self.sessions.push(FakeSession {
                id: id.clone(),
                cwd: "/work/outside".to_owned(),
                title: None,
                updated_at,
            });
            return vec![format!("{id}.jsonl")];
        }
        let at = rng.below(self.sessions.len());
        if pick == 1 {
            let gone = self.sessions.remove(at);
            return vec![format!("{}.jsonl", gone.id)];
        }
        let updated_at = self.stamp();
        let tick = self.tick;
        let Some(session) = self.sessions.get_mut(at) else {
            return Vec::new();
        };
        session.title = Some(format!("From the terminal {tick}"));
        session.updated_at = updated_at;
        vec![format!("{}.jsonl", session.id)]
    }
}
