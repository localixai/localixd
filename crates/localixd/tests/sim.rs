//! The shell simulated (AGENTS.md V2): the real shell loop, on tokio's paused clock, driving the
//! core with the test kit's fake world as its executor: a client opens, initializes, makes
//! sessions while time passes, and the daemon is shut down; the fake world's outcomes come back
//! through the mailbox in an order the seed picks. One seed is one run: two runs of a seed give
//! the same inputs and effects, and the run ends at the core's exit with nothing left running.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

use std::collections::{BTreeSet, VecDeque};
use std::time::Duration;

use localixd::shell::{self, Arrived, Executor, MAILBOX, Mail};
use localixd_contracts::access::DeviceGrant;
use localixd_contracts::frame::{Inbound, ReqId};
use localixd_core::{ClientEvent, ConnId, Core, Effect, Input};
use localixd_testkit::{FakeWorld, Log, Rng, boot};
use serde_json::json;
use tokio::sync::mpsc;

/// The executor of the simulation: the fake world, its outcomes mailed back at once.
struct Fake {
    world: FakeWorld,
    open: BTreeSet<ConnId>,
    mailbox: mpsc::Sender<Mail<()>>,
    rng: Rng,
    conns: u64,
    /// The inputs made of frames the client mailed, as the shell takes them (`Executor::made`).
    made: VecDeque<Input>,
}

impl Executor for Fake {
    type Connection = ();

    async fn execute(&mut self, effect: Effect) {
        self.world.apply(effect, &self.open);
        while let Some(input) = self.world.take(&mut self.rng) {
            self.mailbox.send(Mail::Input(input)).await.unwrap();
        }
    }

    fn open(&mut self, (): ()) -> Input {
        self.conns += 1;
        let conn = ConnId::new(self.conns);
        self.open.insert(conn);
        Input::Client(conn, ClientEvent::Opened(Box::new(DeviceGrant::owner())))
    }

    /// The fake world speaks v2 alone: a frame becomes the core's input as it came.
    async fn arrived(&mut self, frame: Arrived) {
        self.made.push_back(match frame {
            Arrived::Client(conn, frame) => Input::from_client(conn, frame),
            Arrived::Harness(conn, frame) => Input::from_harness(conn, frame),
        });
    }

    fn made(&mut self) -> Option<Input> {
        self.made.pop_front()
    }

    fn heard(&mut self, input: &Input) {
        self.world.log_mut().trace.push(format!("{input:?}"));
        if let Input::Client(conn, ClientEvent::Closed) = input {
            self.open.remove(conn);
        }
    }
}

/// One seeded run of the shell; the log of what clients were sent, and the virtual time it took.
async fn run(seed: u64) -> (Log, Duration, bool) {
    let (post, mailbox) = mpsc::channel(MAILBOX);
    let mut fake = Fake {
        world: FakeWorld::default(),
        open: BTreeSet::new(),
        mailbox: post.clone(),
        rng: Rng::new(seed),
        conns: 0,
        made: VecDeque::new(),
    };
    let started = tokio::time::Instant::now();
    let client = tokio::spawn(async move {
        let mut pace = Rng::new(seed ^ 0x5eed);
        post.send(Mail::Open(())).await.unwrap();
        let conn = ConnId::new(1);
        let mut req = 0;
        let mut request = |method: &str, params| {
            req += 1;
            Mail::Frame(Arrived::Client(
                conn,
                Inbound::Request {
                    req: ReqId::new(req),
                    method: method.to_owned(),
                    params,
                },
            ))
        };
        post.send(request("initialize", json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "sim", "version": "0" } }))).await.unwrap();
        for _ in 0..8 {
            tokio::time::sleep(Duration::from_millis(
                u64::try_from(pace.below(2000)).unwrap(),
            ))
            .await;
            post.send(request(
                "session/new",
                json!({ "cwd": "/work", "mcpServers": [] }),
            ))
            .await
            .unwrap();
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        post.send(Mail::Input(Input::Shutdown)).await.unwrap();
    });
    let core = shell::run(Core::new(boot(seed)), mailbox, &mut fake).await;
    client.await.unwrap();
    let exited =
        fake.world.exited() && fake.world.running().is_empty() && core.next_due().is_none();
    let log = fake.world.log().clone();
    // The open set at the end: the one client never closed.
    log.check(&BTreeSet::from([ConnId::new(1)]))
        .unwrap_or_else(|why| panic!("seed {seed}: {why}"));
    (log, started.elapsed(), exited)
}

#[tokio::test(start_paused = true)]
async fn the_shell_on_a_paused_clock_runs_one_seed_one_way() {
    for seed in 0..16 {
        let (first, took, exited) = run(seed).await;
        assert!(
            exited,
            "seed {seed}: the shell ended before the core's exit"
        );
        let sessions = first
            .answers
            .values()
            .flatten()
            .filter(|answer| {
                answer
                    .as_ref()
                    .is_ok_and(|result| result.get("sessionId").is_some())
            })
            .count();
        assert_eq!(sessions, 8, "seed {seed}: every session/new made a session");
        assert!(
            took >= Duration::from_secs(1),
            "seed {seed}: the virtual clock moved ({took:?})"
        );
        let (again, took_again, _) = run(seed).await;
        assert_eq!(first, again, "seed {seed}: the same seed gave another run");
        assert_eq!(took, took_again);
    }
}
