//! The files and git calls through the core, with budgets (V7): a client's `_ai.localix/files/list`
//! of a folder of 5,000 entries (the most a list answers, `LIST_ENTRIES`) and a
//! `_ai.localix/git/status` of a repository with 1,000 changed files, each from the client's frame
//! through the gate, the root's real path and the shell's answer to the answer the client is
//! sent. What the shell does on the machine is its own bench (`crates/localixd/benches/`); this is
//! the core's share, which every other client waits for (P2, one task).
//!
//! The budgets: a person opening a large folder or a busy repository waits on the machine, but
//! every other client waits on the core meanwhile; 2 ms keeps that under an eighth of a phone's
//! frame budget twice over, and a list of 5,000 entries is the largest the wire carries.
//! Measured on an Apple M5 laptop (2026-11-28, criterion medians): see `crates/core/README.md`.

use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::files::{FileEntry, FileKind, FilesListResult};
use localixd_contracts::ext::git::{GitFile, GitState, GitStatusResult};
use localixd_contracts::frame::{AskId, Inbound, ReqId};
use localixd_contracts::time::Now;
use localixd_contracts::wire::{Count, NonNegative};
use localixd_core::{
    ClientEvent, ConnId, Core, Effect, FilesDone, FolderRead, GitAnswer, GitDone, Input,
    ReadAnswer, ReadCall,
};
use serde_json::{Value, json};

const LIST: Duration = Duration::from_millis(2);
const STATUS: Duration = Duration::from_millis(2);

fn listing() -> Option<FilesListResult> {
    let modified = NonNegative::try_from(1_764_000_000_000.0).ok()?;
    let entries = (0..5_000)
        .map(|n| FileEntry {
            name: format!("file-{n:05}.rs"),
            kind: FileKind::File,
            size: Count::new(n).ok(),
            modified,
        })
        .collect();
    Some(FilesListResult {
        entries,
        truncated: false,
        meta: None,
    })
}

fn status() -> GitStatusResult {
    let files = (0..1_000)
        .map(|n| GitFile {
            path: format!("src/module-{n:04}/index.rs"),
            from: None,
            index: GitState::Unmodified,
            worktree: GitState::Modified,
        })
        .collect();
    GitStatusResult {
        repository: true,
        branch: Some("main".to_owned()),
        head: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
        upstream: None,
        ahead: Count::constant::<0>(),
        behind: Count::constant::<0>(),
        files,
        truncated: false,
        meta: None,
    }
}

/// A core with one owner's connection that said `initialize`.
fn core() -> (Core, ConnId) {
    let mut core = Core::new(localixd_testkit::boot(1));
    let conn = ConnId::new(1);
    let opened = Input::Client(conn, ClientEvent::Opened(Box::new(DeviceGrant::owner())));
    core.on(Now::default(), opened).for_each(drop);
    let init = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "b", "version": "0" } });
    request(&mut core, conn, 0, "initialize", init);
    (core, conn)
}

fn request(core: &mut Core, conn: ConnId, req: u64, method: &str, params: Value) -> Vec<Effect> {
    let frame = Inbound::Request {
        req: ReqId::new(req),
        method: method.to_owned(),
        params,
    };
    core.on(Now::default(), Input::from_client(conn, frame))
        .collect()
}

/// One call from the client's frame to its answer: the root read real, then the shell's answer.
/// Every other effect (a log line) asks nothing back.
fn through(core: &mut Core, conn: ConnId, method: &str, answer: &dyn Fn(AskId) -> Input) -> usize {
    let mut effects = request(core, conn, 1, method, json!({ "root": "/work" }));
    let mut sent = 0;
    while let Some(effect) = effects.pop() {
        if let Effect::Client(..) = effect {
            sent += 1;
        } else if let Effect::Read(ask, ReadCall::Folder(path)) = effect {
            let real = Input::Read(ask, ReadAnswer::Folder(FolderRead::Real(path)));
            effects.extend(core.on(Now::default(), real));
        } else if let Effect::Read(ask, ReadCall::Files(_)) | Effect::Git(ask, _) = effect {
            effects.extend(core.on(Now::default(), answer(ask)));
        }
    }
    sent
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    let (mut core, conn) = core();
    let Some(listed) = listing() else {
        return ExitCode::FAILURE;
    };
    let list = |ask| {
        Input::Read(
            ask,
            ReadAnswer::Files(Ok(FilesDone::Listed(listed.clone()))),
        )
    };
    let statused = status();
    let git = |ask| {
        let done = GitDone::Status(Box::new(statused.clone()));
        Input::Git(ask, GitAnswer::Ended(Ok(done)))
    };
    assert_eq!(
        through(&mut core, conn, "_ai.localix/files/list", &list),
        1,
        "the bench's fixture failed: the list was not answered"
    );
    assert_eq!(
        through(&mut core, conn, "_ai.localix/git/status", &git),
        1,
        "the bench's fixture failed: the status was not answered"
    );
    bench.measure("files/list of 5,000 entries through the core", LIST, || {
        black_box(through(&mut core, conn, "_ai.localix/files/list", &list));
    });
    bench.measure("git/status of 1,000 files through the core", STATUS, || {
        black_box(through(&mut core, conn, "_ai.localix/git/status", &git));
    });
    bench.finish()
}
