//! The scripted fake ACP v2 agent, a port of the TypeScript test kit's (`fake-agent*.ts`,
//! `fake-script.ts`, `fake-options.ts`, `fake-state.ts`, `fake-lane.ts`, `fake-background.ts`)
//! that behaves as that one does on the wire: sessions in its own store, listing two to a page,
//! resuming with replay, options, permissions, forms, links, prompts held behind a running turn,
//! cancelling, closing, failing, and a turn per prompt scripted by its first word
//! ([`script`]). It runs as a harness process on stdio (`fake-agent`, `fault-agent`); its
//! settings are the environment's (`FAKE_AGENT_*`, [`Options::from_env`]) or the bench's
//! store made up front ([`Options::bench`]). With `FAKE_AGENT_ACP=1` ([`Quirk::V1`]) it is a
//! stable ACP v1 agent instead: the same sessions, lanes and scripts, said in v1's shapes (`agent/v1.rs`).

mod abort;
mod background;
mod error;
pub mod fault;
mod handlers;
mod lane;
mod options;
mod questions;
mod rpc;
mod script;
mod sign_in;
mod store;
mod subagent;
mod turn;
mod v1;

pub use abort::Abort;
pub use error::RpcError;
pub use store::{Entry, FakeSession, FakeStore, Role, Shared};

use lane::Lane;
use rpc::{Notifications, Peer, Requests};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

/// The bench's messages: 2,000 bytes each, as the core's tail bench has them.
const BENCH_MESSAGE: usize = 2000;

/// A way the fake agent differs from a plain one, each the TypeScript fake's option of that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quirk {
    /// Sessions need `auth/login` first, as an agent nobody signed in to (`FAKE_AGENT_AUTH=1`).
    RequireAuth,
    /// `session/new` never answers, as a harness that hung; it ends only when cancelled
    /// (`FAKE_AGENT_HANG_NEW=1`).
    HangOnNew,
    /// A resume with a replay ignores `$/cancel_request` and goes on only once the process is
    /// sent SIGUSR1 (`FAKE_AGENT_STALL_REPLAY=1`).
    StallReplay,
    /// The last history entry of a replay comes a moment after its end
    /// (`FAKE_AGENT_TRAIL_REPLAY=1`).
    TrailReplay,
    /// Says the unstable `session.options` (`FAKE_AGENT_SESSION_OPTIONS=1`).
    SessionOptions,
    /// Speaks stable ACP v1 and answers `protocolVersion: 1` to any `initialize`, as a v1 agent
    /// answers a client asking a later version (`FAKE_AGENT_ACP=1`; ACP v1 initialization,
    /// "Version negotiation").
    V1,
    /// Keeps a session in its state file only once it has had a turn, as the agents people run
    /// keep a session only once it has a message: a session made and never prompted is gone for
    /// the next process (`FAKE_AGENT_KEEP_TURNED=1`).
    KeepTurned,
}

/// The variable that turns each quirk on, with `1`.
const QUIRKS: [(&str, Quirk); 7] = [
    ("FAKE_AGENT_AUTH", Quirk::RequireAuth),
    ("FAKE_AGENT_HANG_NEW", Quirk::HangOnNew),
    ("FAKE_AGENT_STALL_REPLAY", Quirk::StallReplay),
    ("FAKE_AGENT_TRAIL_REPLAY", Quirk::TrailReplay),
    ("FAKE_AGENT_SESSION_OPTIONS", Quirk::SessionOptions),
    ("FAKE_AGENT_ACP", Quirk::V1),
    ("FAKE_AGENT_KEEP_TURNED", Quirk::KeepTurned),
];

/// How the fake agent behaves.
#[derive(Debug, Default)]
pub struct Options {
    /// Its name, and its sessions' prefix.
    pub name: String,
    /// Its sessions.
    pub store: FakeStore,
    /// The file the store is kept in after every change (`FAKE_AGENT_STATE`).
    pub state: Option<String>,
    /// How it differs from a plain agent.
    pub quirks: Vec<Quirk>,
    /// A pause between replayed history entries (`FAKE_AGENT_REPLAY_GAP_MS`).
    pub replay_gap: Option<Duration>,
}

impl Options {
    /// The options the environment gives, as `fake-agent-main.ts` reads them: `FAKE_AGENT_NAME`
    /// (`fake`), `FAKE_AGENT_STATE`, `FAKE_AGENT_AUTH`, and the in-process options of the
    /// TypeScript fake as variables of their own.
    ///
    /// # Errors
    /// The state file cannot be read.
    pub async fn from_env(env: &impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let name = env("FAKE_AGENT_NAME").unwrap_or_else(|| "fake".into());
        let state = env("FAKE_AGENT_STATE");
        let store = match &state {
            Some(path) => FakeStore::load(path, &name).await?,
            None => FakeStore::new(&name),
        };
        let replay_gap = env("FAKE_AGENT_REPLAY_GAP_MS")
            .and_then(|ms| ms.parse::<u64>().ok())
            .filter(|ms| *ms > 0)
            .map(Duration::from_millis);
        let quirks = QUIRKS
            .iter()
            .filter(|(key, _)| env(key).as_deref() == Some("1"))
            .map(|(_, quirk)| *quirk)
            .collect();
        Ok(Self {
            name,
            store,
            state,
            quirks,
            replay_gap,
        })
    }

    /// Whether it has `quirk`.
    #[must_use]
    pub fn has(&self, quirk: Quirk) -> bool {
        self.quirks.contains(&quirk)
    }

    /// The bench's harness (TypeScript `bench/src/fake-harness.ts`): `sessions` sessions in
    /// `cwd`, titled `bench <i>`, of which the first `held` replay one history of
    /// `history_bytes` of text, turns of a person's message and an agent's answer of 2,000
    /// bytes each; nothing written to disk.
    #[must_use]
    pub fn bench(cwd: &str, sessions: u64, held: u64, history_bytes: u64) -> Self {
        let words = "word ".repeat(BENCH_MESSAGE / 5);
        let turns = history_bytes.div_ceil(2 * BENCH_MESSAGE as u64);
        let mut history = Vec::new();
        for _ in 0..turns {
            for role in [Role::User, Role::Agent] {
                let text = words.clone();
                history.push(Entry {
                    role,
                    text,
                    message_id: None,
                });
            }
        }
        let history = Rc::new(history);
        let mut store = FakeStore::new("bench");
        for index in 0..sessions {
            let session = store.create(cwd);
            let mut session = session.borrow_mut();
            session.title = Some(format!("bench {index}"));
            if index < held {
                session.history = Rc::clone(&history);
            }
        }
        Self {
            name: "bench".into(),
            store,
            ..Self::default()
        }
    }
}

/// How a run of the fake agent ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Its input ended or its output closed: exit 0.
    Closed,
    /// A `crash` prompt: the process exits 3 mid-turn.
    Crashed,
    /// It could not start: exit 1.
    Failed,
}

impl From<Ended> for std::process::ExitCode {
    fn from(ended: Ended) -> Self {
        match ended {
            Ended::Closed => Self::SUCCESS,
            Ended::Crashed => Self::from(3),
            Ended::Failed => Self::FAILURE,
        }
    }
}

/// Runs `work` as a harness process's whole life: one thread, its tasks on a `LocalSet`. What
/// still waits when it ends (a read of stdin) is dropped with the process, not awaited.
///
/// # Errors
/// What `work` failed with, or that the runtime could not be made.
pub fn run_process(work: impl Future<Output = Result<Ended, String>>) -> Result<Ended, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("runtime: {error}"))?;
    let ended = tokio::task::LocalSet::new().block_on(&runtime, work);
    runtime.shutdown_background();
    ended
}

/// The fake agent as `fake-agent-main.ts` starts it: its pid written to `FAKE_AGENT_PID`, its
/// options from the environment.
///
/// # Errors
/// The pid or the state file could not be written or read.
pub async fn serve_from_env(env: &impl Fn(&str) -> Option<String>) -> Result<Ended, String> {
    if let Some(path) = env("FAKE_AGENT_PID") {
        let pid = std::process::id().to_string();
        tokio::fs::write(&path, pid)
            .await
            .map_err(|error| format!("{path}: {error}"))?;
    }
    Ok(serve(Options::from_env(env).await?).await)
}

/// The agent's state, owned by its one thread.
struct Agent {
    /// How it behaves; its `store` is moved out into [`Agent::store`] at start.
    options: Options,
    store: RefCell<FakeStore>,
    peer: Rc<Peer>,
    lanes: RefCell<HashMap<String, Rc<RefCell<Lane>>>>,
    /// Each session's replay under way: its turn's updates wait for it (v2 `session/resume`).
    replays: RefCell<HashMap<String, Abort>>,
    signed_in: Cell<bool>,
    /// Raised by a `crash` prompt.
    crashed: Abort,
    /// Raised by SIGUSR1: a stalled replay goes on.
    released: Abort,
    /// What the v1 lane keeps of the connection; unused by a v2 agent.
    v1: v1::V1,
}

/// Runs the fake agent on stdio until its input ends, its output closes or it crashes. Must run
/// inside a `LocalSet`.
pub async fn serve(mut options: Options) -> Ended {
    let (peer, outbox) = Peer::new();
    let store = RefCell::new(std::mem::take(&mut options.store));
    let agent = Rc::new(Agent {
        signed_in: Cell::new(!options.has(Quirk::RequireAuth)),
        store,
        options,
        peer: Rc::clone(&peer),
        lanes: RefCell::default(),
        replays: RefCell::default(),
        crashed: Abort::default(),
        released: Abort::default(),
        v1: v1::V1::default(),
    });
    tokio::task::spawn_local(rpc::write_all(
        Rc::clone(&peer),
        outbox,
        tokio::io::stdout(),
    ));
    if agent.options.has(Quirk::StallReplay) {
        tokio::task::spawn_local(release_on_signal(agent.released.clone()));
    }
    let requests: Requests = {
        let agent = Rc::clone(&agent);
        Rc::new(move |method, params, cancel, id| {
            let call = handlers::Request {
                method,
                params,
                cancel,
                id,
            };
            Box::pin(handlers::request(Rc::clone(&agent), call))
        })
    };
    let notifications: Notifications = {
        let agent = Rc::clone(&agent);
        Rc::new(move |method, params| handlers::notified(&agent, method, params))
    };
    let input = tokio::io::BufReader::new(tokio::io::stdin());
    tokio::select! {
        () = rpc::serve(Rc::clone(&peer), input, requests, notifications) => Ended::Closed,
        () = peer.closed().wait() => Ended::Closed,
        () = agent.crashed.wait() => Ended::Crashed,
    }
}

/// Raises `released` at the first SIGUSR1; a signal that cannot be listened for never comes.
async fn release_on_signal(released: Abort) {
    use tokio::signal::unix::{SignalKind, signal};
    if let Ok(mut signals) = signal(SignalKind::user_defined1())
        && signals.recv().await.is_some()
    {
        released.abort();
    }
}
