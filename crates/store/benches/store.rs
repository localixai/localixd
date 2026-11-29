//! The store's hot calls, with budgets (V7, test-criterion-bench): a call slower than its budget
//! fails `cargo bench -p localixd-store` (the gate is `localixd-bench`'s). Each call runs against a file in a temporary folder
//! (WAL, `synchronous = FULL`, as the daemon runs it) that already holds 1000 sessions and the
//! facts of three harnesses, so reads go through a real index and writes through a real commit.
//!
//! The budgets are what a client's request may spend here, not the measurement: a page of the
//! session list maps up to 200 harness sessions to ids (`id_for`, `get`), and the daemon answers a
//! page within a frame (16 ms), so a read gets 20 µs. A write is a person's act or a harness's
//! report (a new session, a rename, its facts), each waiting on one commit and fsync, so a write
//! gets 20 ms. A harness's list page of 100 sessions (`records`) gets the same: seen, 100 reads
//! (2 ms); new, 100 ids in one commit and one fsync (20 ms, one write's; an fsync per id would
//! spend it many times over). Each budget is that need, far above what a laptop measures, so it catches a
//! regression of kind (a lost index, a statement prepared per call, a sync per read), not noise.

use std::hint::black_box;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::SessionKey;
use localixd_store::SqliteStore;
use serde::{Deserialize, Serialize};

/// A small facts type of the port's shape: keys left out when unknown.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Facts {
    #[serde(skip_serializing_if = "Option::is_none")]
    options_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    models: Option<Vec<String>>,
}

const READ: Duration = Duration::from_micros(20);
const WRITE: Duration = Duration::from_millis(20);
const PAGE_SEEN: Duration = Duration::from_millis(2);
const SESSIONS: usize = 1000;
/// A harness's list page, as the bench's fake harness and Claude Code's adapter give one.
const PAGE: usize = 100;

#[expect(
    clippy::panic,
    reason = "a bench cannot measure a store that does not open"
)]
fn must<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("the bench's store failed: {error}"))
}

fn harness(name: &str) -> HarnessId {
    must(HarnessId::try_from(name.to_owned()))
}

fn filled(path: &Path) -> (SqliteStore, Vec<SessionId>) {
    let mut store = must(SqliteStore::open(path));
    let a = harness("bench-a");
    let ids = (0..SESSIONS)
        .map(|n| must(store.id_for(&a, &format!("session-{n}"), "/home/p")))
        .collect();
    for name in ["bench-a", "bench-b", "bench-c"] {
        let facts = Facts {
            options_at: Some("1.0.0".to_owned()),
            models: Some((0..20).map(|n| format!("model-{n}")).collect()),
        };
        must(store.save_facts(&harness(name), &facts));
    }
    (store, ids)
}

/// A page of `PAGE` keys of harness `a`, sessions named `{prefix}{first}` on.
fn page(a: &HarnessId, prefix: &str, first: usize) -> Vec<SessionKey> {
    (first..first + PAGE)
        .map(|n| SessionKey {
            harness: a.clone(),
            harness_session: format!("{prefix}{n}"),
            cwd: "/home/p".to_owned(),
        })
        .collect()
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    let dir = must(tempfile::tempdir());
    let (mut store, ids) = filled(&dir.path().join("daemon.db"));
    let a = harness("bench-a");
    let mut n = 0_usize;
    let mut next = || {
        n = n.wrapping_add(1);
        n % SESSIONS
    };
    bench.measure("id_for (seen)", READ, || {
        let session = format!("session-{}", next());
        black_box(must(store.id_for(&a, &session, "/home/p")));
    });
    bench.measure("get", READ, || {
        black_box(must(store.get(&ids[next()])));
    });
    bench.measure("find", READ, || {
        let session = format!("session-{}", next());
        black_box(must(store.find(&a, &session)));
    });
    bench.measure("facts", READ, || {
        black_box(must(store.facts::<Facts>(&a)));
    });
    let seen: Vec<Vec<SessionKey>> = (0..SESSIONS / PAGE)
        .map(|n| page(&a, "session-", n * PAGE))
        .collect();
    bench.measure("records (a page of 100, seen)", PAGE_SEEN, || {
        black_box(must(store.records(&seen[next() % seen.len()])));
    });
    let mut pages = 0_usize;
    bench.measure("records (a page of 100, new)", WRITE, || {
        pages = pages.wrapping_add(1);
        black_box(must(store.records(&page(&a, "page-", pages * PAGE))));
    });
    let mut fresh = 0_u64;
    bench.measure("id_for (new)", WRITE, || {
        fresh = fresh.wrapping_add(1);
        black_box(must(store.id_for(&a, &format!("new-{fresh}"), "/home/p")));
    });
    bench.measure("rename", WRITE, || {
        must(store.rename(&ids[next()], "A title"));
    });
    bench.measure("save_facts", WRITE, || {
        let change = Facts {
            options_at: Some("1.0.1".to_owned()),
            models: None,
        };
        must(store.save_facts(&a, &change));
    });
    must(store.close());
    bench.finish()
}
