//! Detection over a realistic PATH, with budgets (V7, test-criterion-bench): a detection slower
//! than its budget fails `cargo bench -p localixd-registry` (the gate is `localixd-bench`'s).
//!
//! The machine is a developer's laptop: twelve PATH folders holding 2,400 commands (Homebrew's
//! 700, the system's 1,100, a few hundred more under `/usr/local`, cargo, nvm, bun, pnpm and uv),
//! 40 of them links into `node_modules`, 6 pnpm shims, 4 uv tool links; the registry's 40
//! entries (npx, uvx and builds for every platform). Every read is answered from memory, so what
//! is measured is the decision alone, every round of it: the reads themselves are the file system
//! adapter's, each bounded at 2 s.
//!
//! The budgets are what waits on it. Detection runs at the daemon's start and on a client's
//! refresh, before `_ai.localix/harnesses/list` answers: within a frame of the web (16 ms) beside
//! the reads, so 10 ms for every round and 4 ms for the last one (all reads answered). Each is
//! far above what a laptop measures, so it catches a regression of kind (a folder rescanned per
//! entry, an index rebuilt per command), not noise.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_registry::{
    Answer, DetectMachine, Detection, Entry, FileEntry, FileStat, Platform, Read, Snapshot, detect,
    detect_with, parse_entry,
};
use serde_json::json;

const ROUNDS: Duration = Duration::from_millis(10);
const LAST: Duration = Duration::from_millis(4);

/// The machine's files, answered from memory.
#[derive(Default)]
struct Machine {
    lists: BTreeMap<String, Vec<FileEntry>>,
    reals: BTreeMap<String, String>,
    files: BTreeMap<String, (u64, String)>,
}

impl Machine {
    fn command(&mut self, dir: &str, name: &str, real: Option<String>) {
        let path = format!("{dir}/{name}");
        let link = real.is_some();
        self.lists
            .entry(dir.to_owned())
            .or_default()
            .push(FileEntry {
                name: name.to_owned(),
                link,
                file: !link,
            });
        let at = real.unwrap_or_else(|| path.clone());
        self.files
            .entry(at.clone())
            .or_insert((40_000, "\u{7f}ELF".to_owned()));
        self.reals.insert(path, at);
    }

    fn answer(&self, read: &Read) -> Answer {
        match read {
            Read::List(dir) => Answer::List(self.lists.get(dir).cloned().unwrap_or_default()),
            Read::Real(path) => Answer::Real(
                self.reals
                    .get(path)
                    .cloned()
                    .or_else(|| self.files.contains_key(path).then(|| path.clone())),
            ),
            Read::Stat(path) => {
                let target = self.reals.get(path).unwrap_or(path);
                Answer::Stat(self.files.get(target).map(|(size, _)| FileStat {
                    file: true,
                    size: *size,
                    executable: true,
                }))
            }
            Read::Head(path, limit) => {
                let target = self.reals.get(path).unwrap_or(path);
                Answer::Head(
                    self.files
                        .get(target)
                        .map(|(_, text)| text.chars().take(*limit).collect()),
                )
            }
        }
    }
}

fn laptop() -> (Machine, String) {
    let mut machine = Machine::default();
    let home = "/Users/me";
    let folders = [
        ("/opt/homebrew/bin", 700),
        ("/usr/bin", 1_000),
        ("/bin", 40),
        ("/usr/sbin", 60),
        ("/usr/local/bin", 200),
        ("/Users/me/.cargo/bin", 30),
        ("/Users/me/.local/bin", 20),
        ("/Users/me/.bun/bin", 10),
        ("/Users/me/pnpm", 10),
        ("/Users/me/.nvm/versions/node/v25/bin", 30),
        ("/Users/me/go/bin", 200),
        ("/Users/me/.localixd/bin", 100),
    ];
    for (dir, count) in folders {
        for at in 0..count {
            let real =
                (at % 3 == 0).then(|| format!("{dir}/../Cellar/tool-{at}/1.0/bin/tool-{at}"));
            machine.command(dir, &format!("tool-{at}"), real);
        }
    }
    let nvm = "/Users/me/.nvm/versions/node/v25";
    for at in 0..40 {
        let package = format!("{nvm}/lib/node_modules/@maker-{at}/agent-{at}");
        machine.command(
            &format!("{nvm}/bin"),
            &format!("agent-{at}"),
            Some(format!("{package}/dist/cli.js")),
        );
        machine.files.insert(
            format!("{package}/dist/cli.js"),
            (2_000, "#!/usr/bin/env node".to_owned()),
        );
        let manifest = json!({ "name": format!("@maker-{at}/agent-{at}"), "bin": { format!("agent-{at}"): "dist/cli.js" } });
        machine.files.insert(
            format!("{package}/package.json"),
            (600, manifest.to_string()),
        );
    }
    for at in 0..6 {
        let store = format!("{home}/pnpm/global/5/.pnpm/p{at}@1.0.0/node_modules/p{at}");
        let shim = format!(
            "#!/bin/sh\nexec node \"$basedir/global/5/.pnpm/p{at}@1.0.0/node_modules/p{at}/bin/run.js\" \"$@\"\n"
        );
        machine
            .lists
            .entry(format!("{home}/pnpm"))
            .or_default()
            .push(FileEntry {
                name: format!("p{at}"),
                link: false,
                file: true,
            });
        machine
            .files
            .insert(format!("{home}/pnpm/p{at}"), (shim.len() as u64, shim));
        machine.files.insert(
            format!("{store}/bin/run.js"),
            (100, "#!/usr/bin/env node".to_owned()),
        );
    }
    for at in 0..4 {
        let tool = format!("{home}/.local/share/uv/tools/py-agent-{at}/bin/py-agent-{at}");
        machine.command(
            &format!("{home}/.local/bin"),
            &format!("py-agent-{at}"),
            Some(tool),
        );
    }
    let path = folders
        .iter()
        .map(|(dir, _)| *dir)
        .collect::<Vec<_>>()
        .join(":");
    (machine, path)
}

fn registry() -> Vec<Entry> {
    (0..40)
        .filter_map(|at| {
            let builds: serde_json::Map<String, serde_json::Value> = Platform::ALL
                .iter()
                .map(|platform| (platform.as_str().to_owned(), json!({ "archive": "https://e.example/a.tgz", "cmd": format!("./tool-{}", at * 7) })))
                .collect();
            let distribution = match at % 3 {
                0 => json!({ "npx": { "package": format!("@maker-{at}/agent-{at}@1.0.0"), "args": ["--acp"] } }),
                1 => json!({ "uvx": { "package": format!("py-agent-{}", at % 5) }, "binary": builds }),
                _ => json!({ "binary": builds }),
            };
            let raw = json!({ "id": format!("agent-{at}"), "name": "Agent", "version": "1.0.0", "description": "d", "distribution": distribution });
            parse_entry(&raw).ok()
        })
        .collect()
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    let (files, path) = laptop();
    let entries = registry();
    let machine = DetectMachine {
        path: Some(path),
        platform: Some(Platform::DarwinAarch64),
        excluded: vec!["/Users/me/.localixd".to_owned()],
    };
    // A fixture that finds nothing would measure nothing: the npm installs and the uv tools are
    // there to be found.
    let found = detect_with(&entries, &machine, |read| files.answer(read));
    if found.len() < 14 {
        return ExitCode::FAILURE;
    }
    bench.measure(
        "detection, every round, 2,400 commands and 40 entries",
        ROUNDS,
        || {
            black_box(detect_with(black_box(&entries), &machine, |read| {
                files.answer(read)
            }));
        },
    );
    let mut snapshot = Snapshot::new();
    while let Detection::Needs(reads) = detect(&entries, &machine, &snapshot) {
        for read in &reads {
            snapshot.answer(read, files.answer(read));
        }
    }
    bench.measure(
        "detection, the last round (every read answered)",
        LAST,
        || {
            let _found = black_box(detect(black_box(&entries), &machine, &snapshot));
        },
    );
    bench.finish()
}
