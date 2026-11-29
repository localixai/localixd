//! The keeper simulated (AGENTS.md V2): the real keeper task, its link machine, effects and
//! status writes, on tokio's paused clock over a relay whose every dial plays a script the seed
//! rolls ([`relay`]), for four hours of the link's life; every step of the log is held to the
//! model ([`check`]), and each seed is run twice to the same log. One seed replays one run:
//! `LOCALIXD_SIM_SEED=<n> cargo test -p localixd --lib link::sim`. A keeper that spins (a due
//! moment that never passes, a loop that wakes itself) never lets the paused clock move, so each
//! run is bounded by counts, never by real time: at most [`MOST_STEPS`] polls of the keeper's
//! loop and [`MOST_EVENTS`] things seen by the relay; past either, the seed fails with its
//! number.

mod check;
mod relay;

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;

use super::keeper::{Running, Setup, start_on};
use crate::log::Logger;
use relay::{Dice, Log, Relay, Seen};

const SEEDS: u64 = 64;
/// How long each run keeps the link.
const HORIZON: Duration = Duration::from_hours(4);
/// The polls of the keeper's loop one run may take: ten times what four hours took at most
/// over the 64 seeds when it was set (1 518, seed 53), so only a spin reaches it.
const MOST_STEPS: u64 = 16_000;
/// The things one run's relay may see, by the same measure (2 057 at most, seed 53).
const MOST_EVENTS: usize = 1 << 15;

/// The keeper's loop, its polls counted; past [`MOST_STEPS`] it ends.
struct Bounded {
    inner: Running,
    steps: Arc<AtomicU64>,
}

impl Future for Bounded {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        if self.steps.fetch_add(1, Ordering::Relaxed) >= MOST_STEPS {
            return Poll::Ready(());
        }
        self.inner.as_mut().poll(context)
    }
}

/// One run of `seed`: the relay's log, in order, or why the run was cut off.
fn run(seed: u64) -> Result<Vec<(u64, Seen)>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(async move {
        let home = tempfile::tempdir().unwrap();
        let link = "[link]\nurl = \"wss://relay.test/daemon/link\"\n";
        std::fs::write(home.path().join("daemon.toml"), link).unwrap();
        std::fs::write(home.path().join("link.token"), "the-credential\n").unwrap();
        let env = BTreeMap::new();
        let view = crate::devices::read_view(home.path(), &env).unwrap();
        let (mailbox, _shell) = mpsc::channel(1);
        let (to, mut from) = mpsc::channel(MOST_EVENTS);
        let log = Log::new(Instant::now(), to);
        let relay = Relay {
            dice: Dice::new(seed),
            log: log.clone(),
        };
        let setup = Setup {
            home: home.path().to_path_buf(),
            env,
            log: Logger::from_env(None),
            mailbox,
            view,
            seed,
        };
        let (link, _desk, running) = start_on(setup, Box::new(relay)).await.unwrap();
        let steps = Arc::new(AtomicU64::new(0));
        let inner = running;
        let running = tokio::spawn(Bounded {
            inner,
            steps: Arc::clone(&steps),
        });
        // A keeper cut off by its bound ends its loop, so the paused clock moves on and the
        // horizon comes; `stop` then reaches no keeper and returns.
        tokio::time::sleep(HORIZON).await;
        link.stop().await;
        running.await.unwrap();
        let steps = steps.load(Ordering::Relaxed);
        if steps > MOST_STEPS {
            return Err(format!("past {MOST_STEPS} polls of the keeper: it spins"));
        }
        if log.overflowed() {
            return Err(format!("past {MOST_EVENTS} events: the keeper spins"));
        }
        let mut events = Vec::new();
        while let Ok(event) = from.try_recv() {
            events.push(event);
        }
        Ok(events)
    })
}

/// [`run`], its seed failed with its number when it was cut off.
fn bounded(seed: u64) -> Vec<(u64, Seen)> {
    run(seed).unwrap_or_else(|why| panic!("seed {seed}: {why}\n(replay: LOCALIXD_SIM_SEED={seed})"))
}

#[test]
fn the_keeper_holds_the_link_model_over_seeded_relays() {
    let seeds: Vec<u64> = match std::env::var("LOCALIXD_SIM_SEED") {
        Ok(seed) => vec![seed.parse().unwrap()],
        Err(_) => (0..SEEDS).collect(),
    };
    let stop = u64::try_from(HORIZON.as_millis()).unwrap();
    let mut total = check::Counts::default();
    for seed in seeds {
        let first = bounded(seed);
        let counts = check::check(&first, stop).unwrap_or_else(|error| {
            panic!("seed {seed}: {error}\n(replay: LOCALIXD_SIM_SEED={seed})")
        });
        assert_eq!(first, bounded(seed), "seed {seed} replays its run");
        total.dials += counts.dials;
        total.ups += counts.ups;
        total.given_up += counts.given_up;
        total.silent += counts.silent;
        total.spares += counts.spares;
    }
    // The relays reached every path the model names: ups, give-ups, silences, spares.
    if std::env::var("LOCALIXD_SIM_SEED").is_err() {
        assert!(total.ups > 0 && total.given_up > 0 && total.silent > 0 && total.spares > 0);
        assert!(total.dials > total.ups, "{total:?}");
    }
}
