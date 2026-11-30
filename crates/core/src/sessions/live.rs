//! The sessions the daemon serves now: who watches each, what its harness last said of it, and the
//! work waiting for its opening. One opening of a session at a time: two clients loading one
//! session each get its whole history, in turn.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::meta::TurnState;
use localixd_contracts::stream::Cursor;
use localixd_contracts::time::Now;
use serde_json::Value;

use super::book::Bounds;
use crate::ConnId;
use crate::machine::Caller;

/// How a client opens a session: after its cursor, with the whole history or its newest part,
/// or from now on (ACP's resume without `replayFrom`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum How {
    /// No history: every update from now on, with the running turn from its start.
    Now,
    /// The whole history, or its newest part within the bounds (`_ai.localix/tail`).
    Start(Option<Bounds>),
    /// The updates after the cursor; when it cannot be resumed, the history (its tail if said).
    After(Cursor, Option<Bounds>),
}

/// What waits for the session's opening.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Work {
    /// A client opens it (`session/resume`), answered with the session's state.
    Open {
        /// Who asked.
        from: Caller,
        /// From where.
        how: How,
        /// The folder it asked with.
        cwd: String,
        /// The MCP servers it asked with.
        mcp: Value,
    },
    /// A prompt from a client not watching it yet: opened from now on, then put.
    Prompt {
        /// Who asked.
        from: Caller,
        /// The prompt's params as sent.
        raw: Value,
        /// Its resend key, if it had one.
        key: Option<String>,
    },
}

impl Work {
    pub(crate) const fn from(&self) -> Caller {
        match self {
            Self::Open { from, .. } | Self::Prompt { from, .. } => *from,
        }
    }
}

/// A replay of the history the harness is giving: to whom (none: given up on, dropped) and,
/// for a tail, the bounds its end is cut to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Replay {
    pub(crate) to: Option<ConnId>,
    pub(crate) tail: Option<Bounds>,
}

/// A session served now.
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a fact its own event changes (a turn, a move, the harness's process, its first turn, an opening, a replay's end); no two are one state"
)]
pub(crate) struct Live {
    pub(crate) harness: HarnessId,
    pub(crate) harness_session: String,
    pub(crate) cwd: String,
    pub(crate) peers: BTreeSet<ConnId>,
    /// A turn is under way (D6: only `session/cancel` ends one early).
    pub(crate) running: bool,
    /// Work beside the turn the harness last listed (`state_update.background`).
    pub(crate) background: usize,
    /// Not kept by its harness yet (made by `session/new`, never prompted): its picker offers
    /// every harness.
    pub(crate) switchable: bool,
    /// Moving to another harness (`moves.rs`): what else asks waits in `queue` until it is there.
    pub(crate) moving: bool,
    /// The harness has it open; false after its process ended.
    pub(crate) open: bool,
    /// Its harness keeps it (it had a turn, or the harness listed it): one not kept is made anew
    /// when its harness no longer finds it (`remade.rs`).
    pub(crate) kept: bool,
    pub(crate) replay: Option<Replay>,
    pub(crate) replay_joined: bool,
    /// The peer the harness last replayed to, while history may trail that replay's end.
    pub(crate) trailing: Option<ConnId>,
    pub(crate) options: Vec<Value>,
    pub(crate) commands: Option<Value>,
    /// The number of the running turn's first update, for a client joining mid-turn.
    pub(crate) turn_from: Option<u64>,
    /// An opening is under way; what else waits for it is `queue`.
    pub(crate) opening: bool,
    pub(crate) queue: VecDeque<Work>,
    pub(crate) mcp_servers: Option<Value>,
    pub(crate) made_mcp: Option<Value>,
    /// When its harness last spoke of it or the daemon last asked of it.
    pub(crate) spoke_at: Option<Now>,
    /// Its open questions, by the sessions' number for each.
    pub(crate) asks: BTreeSet<u64>,
    /// The turn's state as the list last heard it (`Event::Turned`).
    pub(crate) turn: TurnState,
    /// The title its harness last gave it (`Event::Titled`).
    pub(crate) title: Option<String>,
    /// The title the person gave it (`_ai.localix/session/rename`, kept by the store): what its
    /// watchers are told in place of the harness's.
    pub(crate) person_title: Option<String>,
}

impl Live {
    pub(crate) fn new(harness: HarnessId, harness_session: String, cwd: String) -> Self {
        Self {
            harness,
            harness_session,
            cwd,
            peers: BTreeSet::new(),
            running: false,
            background: 0,
            switchable: false,
            moving: false,
            open: false,
            kept: false,
            replay: None,
            replay_joined: false,
            trailing: None,
            options: Vec::new(),
            commands: None,
            turn_from: None,
            opening: false,
            queue: VecDeque::new(),
            mcp_servers: None,
            made_mcp: None,
            spoke_at: None,
            asks: BTreeSet::new(),
            turn: TurnState::Idle,
            title: None,
            person_title: None,
        }
    }

    /// Something runs in it: its turn, or work the harness reported beside it.
    pub(crate) const fn busy(&self) -> bool {
        self.running || self.background > 0
    }

    /// The turn's state as a list shows it.
    pub(crate) fn turn_state(&self) -> TurnState {
        if !self.asks.is_empty() {
            TurnState::Waiting
        } else if self.running {
            TurnState::Running
        } else {
            TurnState::Idle
        }
    }

    /// Nothing needs it open: nobody watches, nothing runs, nothing asks, nobody opens it.
    pub(crate) fn unneeded(&self) -> bool {
        self.peers.is_empty()
            && !self.busy()
            && self.asks.is_empty()
            && !self.opening
            && !self.moving
    }
}

/// The most subagent sessions followed at once, over every session (S6): a parent's subagent
/// named past it is not followed, and its own updates are dropped as any unknown session's.
pub(crate) const MOST_SUBAGENTS: usize = 1024;

/// The live sessions by our id and by the harness session each stands for, and the subagents'
/// own sessions by the session that started each (its parent's `subagent_update` names it).
#[derive(Debug, Clone, Default)]
pub(crate) struct Table {
    by_id: BTreeMap<SessionId, Live>,
    by_harness: BTreeMap<(HarnessId, String), SessionId>,
    subagents: BTreeMap<(HarnessId, String), SessionId>,
}

impl Table {
    pub(crate) fn get(&self, id: &SessionId) -> Option<&Live> {
        self.by_id.get(id)
    }

    pub(crate) fn get_mut(&mut self, id: &SessionId) -> Option<&mut Live> {
        self.by_id.get_mut(id)
    }

    pub(crate) fn len(&self) -> usize {
        self.by_id.len()
    }

    /// The session a harness's own session id stands for.
    pub(crate) fn of(&self, harness: &HarnessId, harness_session: &str) -> Option<SessionId> {
        self.by_harness
            .get(&(harness.clone(), harness_session.to_owned()))
            .cloned()
    }

    pub(crate) fn add(&mut self, id: SessionId, live: Live) {
        self.by_harness.insert(
            (live.harness.clone(), live.harness_session.clone()),
            id.clone(),
        );
        self.by_id.insert(id, live);
    }

    pub(crate) fn remove(&mut self, id: &SessionId) -> Option<Live> {
        let live = self.by_id.remove(id)?;
        self.by_harness
            .remove(&(live.harness.clone(), live.harness_session.clone()));
        self.subagents.retain(|_, parent| parent != id);
        Some(live)
    }

    /// Follows the harness's session `child`, a subagent `parent` started; none past
    /// [`MOST_SUBAGENTS`], and never one of the harness's own sessions.
    pub(crate) fn follow_subagent(&mut self, harness: &HarnessId, child: &str, parent: &SessionId) {
        let key = (harness.clone(), child.to_owned());
        if self.by_harness.contains_key(&key)
            || (self.subagents.len() >= MOST_SUBAGENTS && !self.subagents.contains_key(&key))
        {
            return;
        }
        self.subagents.insert(key, parent.clone());
    }

    /// The session that started the harness's session `child`, when that is a subagent's.
    pub(crate) fn parent_of(&self, harness: &HarnessId, child: &str) -> Option<SessionId> {
        self.subagents
            .get(&(harness.clone(), child.to_owned()))
            .cloned()
    }

    /// The harness running subagent `child`, when `conn` watches the session that started it:
    /// who may stop that subagent's work (S1, by the parent's grant).
    pub(crate) fn subagent_watched_by(&self, child: &str, conn: ConnId) -> Option<HarnessId> {
        self.subagents
            .iter()
            .find_map(|((harness, theirs), parent)| {
                let watched = self
                    .by_id
                    .get(parent)
                    .is_some_and(|live| live.peers.contains(&conn));
                (theirs == child && watched).then(|| harness.clone())
            })
    }

    /// Whether a session of the harness keeps its process running: one watched, turning, with work
    /// beside a turn, or asking. A session held open after its last watcher left does not.
    pub(crate) fn holds(&self, harness: &HarnessId) -> bool {
        self.by_id.values().any(|live| {
            live.harness == *harness
                && (!live.peers.is_empty() || live.busy() || !live.asks.is_empty())
        })
    }

    /// Whether any session has a turn running, work beside one or a question waiting: what a
    /// retiring daemon waits out (D6).
    pub(crate) fn turning(&self) -> bool {
        self.by_id
            .values()
            .any(|live| live.busy() || !live.asks.is_empty())
    }

    /// The sessions with no turn yet, which may still move, in another harness than `harness`.
    pub(crate) fn switchable_besides(&self, harness: &HarnessId) -> Vec<SessionId> {
        self.by_id
            .iter()
            .filter(|(_, live)| live.switchable && live.harness != *harness)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The sessions of one harness.
    pub(crate) fn in_harness(&self, harness: &HarnessId) -> Vec<SessionId> {
        self.by_id
            .iter()
            .filter(|(_, live)| live.harness == *harness)
            .map(|(id, _)| id.clone())
            .collect()
    }
}
