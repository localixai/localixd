//! Agents of the registry already installed, found at the start from the registry's cache with no
//! network and no setting (site/content/docs/harnesses.md "Where harnesses come from"): what a client sees of
//! them at `initialize`. The case's machine (`prepare`) has, first on PATH, a build under a
//! compound name, an npm global install through its link into `node_modules`, a plain word outside
//! its maker's folder (not taken), two more entries that would run the same build (one kept: the
//! first id), one the person's `harnesses.toml` hides (`disabled = true`), and an entry that no
//! longer reads.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use localixd_conformance::{Daemon, Failure, Home, Outcome, ensure};
use serde_json::{Value, json};

fn failed(what: &str) -> impl Fn(std::io::Error) -> Failure + '_ {
    move |error| Failure(format!("{what}: {error}"))
}

fn executable(path: &Path, text: &str) -> Outcome {
    std::fs::write(path, text).map_err(failed("a command"))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .map_err(failed("its mode"))
}

/// An entry whose build for every platform runs `cmd acp`.
fn build(id: &str, name: &str, cmd: &str) -> Value {
    let targets: serde_json::Map<String, Value> = [
        "darwin-aarch64",
        "darwin-x86_64",
        "linux-aarch64",
        "linux-aarch64-musl",
        "linux-x86_64",
        "linux-x86_64-musl",
        "windows-aarch64",
        "windows-x86_64",
    ]
    .iter()
    .map(|platform| {
        (
            (*platform).to_owned(),
            json!({ "archive": "https://e.example/a.tgz", "cmd": cmd, "args": ["acp"] }),
        )
    })
    .collect();
    json!({ "id": id, "name": name, "version": "1.0.0", "description": "A build", "distribution": { "binary": targets } })
}

fn npx(id: &str, name: &str) -> Value {
    json!({
        "id": id, "name": name, "version": "1.2.3", "description": "An npm agent",
        "distribution": { "npx": { "package": "@example/agent@1.2.3", "args": ["--acp"] } },
    })
}

/// The machine and the cache a case finds its agents in.
pub(crate) fn prepare(case: &str, home: &Home) -> Outcome {
    if case != "harnesses_detected_from_cache" {
        return Ok(());
    }
    let bin = home.bin();
    executable(&bin.join("fake-acp-agent"), "#!/bin/sh\nexit 0\n")?;
    executable(&bin.join("lxcfagent"), "#!/bin/sh\nexit 0\n")?;
    executable(&bin.join("hidden-acp-agent"), "#!/bin/sh\nexit 0\n")?;
    let package = bin.join("lib/node_modules/@example/agent");
    std::fs::create_dir_all(package.join("bin")).map_err(failed("a package"))?;
    executable(&package.join("bin/run.js"), "#!/usr/bin/env node\n")?;
    let manifest =
        json!({ "name": "@example/agent", "version": "1.2.3", "bin": { "example": "bin/run.js" } });
    std::fs::write(package.join("package.json"), manifest.to_string())
        .map_err(failed("a manifest"))?;
    std::os::unix::fs::symlink(
        "lib/node_modules/@example/agent/bin/run.js",
        bin.join("example"),
    )
    .map_err(failed("a link"))?;
    let entries = json!([
        build("fake-build", "Fake build", "./dist/fake-acp-agent"),
        npx("example-agent", "Example Agent"),
        build("plain-word", "Plain word", "./lxcfagent"),
        build("zeta-same", "Same build", "./fake-acp-agent"),
        build("alpha-same", "Same build", "./bin/fake-acp-agent"),
        build("hidden-agent", "Hidden agent", "./hidden-acp-agent"),
        { "id": "broken", "name": "Broken" },
    ]);
    let cache = json!({ "url": "https://r.example/registry.json", "fetchedAt": "2026-11-28T00:00:00.000Z", "entries": entries, "icons": {} });
    std::fs::write(home.path().join("registry.cache.json"), cache.to_string())
        .map_err(failed("the cache"))?;
    let config = home.path().join("harnesses.toml");
    let mut harnesses = std::fs::read_to_string(&config).map_err(failed("harnesses.toml"))?;
    harnesses.push_str("\n[[harness]]\nid = \"hidden-agent\"\ndisabled = true\n");
    std::fs::write(&config, harnesses).map_err(failed("harnesses.toml"))
}

/// `initialize` lists the agents found on this machine beside the person's own, as `detected`
/// and ready: the build, the npm install, one of the three entries that run the same build. The
/// plain word outside its maker's folder is not taken, the one the person hides is hidden, the
/// entry that no longer reads is left out.
pub(crate) fn harnesses_detected_from_cache(daemon: &mut Daemon) -> Outcome {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let answer = daemon.request(
        "initialize",
        &json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info }),
    )?;
    let harnesses = &answer["result"]["_meta"]["ai.localix/daemon"]["harnesses"];
    let ids: Vec<&str> = harnesses
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|harness| harness["id"].as_str())
        .collect();
    ensure(
        ids.contains(&"example-agent") && ids.contains(&"alpha-same"),
        || format!("not found: {harnesses}"),
    )?;
    ensure(
        !ids.contains(&"plain-word")
            && !ids.contains(&"zeta-same")
            && !ids.contains(&"hidden-agent"),
        || format!("found what is not there: {harnesses}"),
    )
}

/// `_ai.localix/harnesses/refresh` (site/content/docs/harnesses.md "`requires`, states and versions"): checked
/// again with nothing new, nothing changed; then an agent of the registry installed here since the
/// start (its build on PATH, the registry's cache naming it; the registry itself unreachable, so
/// the cache is what is read) is found by the next refresh: every client is told
/// `_ai.localix/harnesses/changed` first, and the answer names it among the changed.
pub(crate) fn harnesses_refresh_finds_installed(daemon: &mut Daemon) -> Outcome {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let init = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info });
    daemon.request("initialize", &init)?;
    let same = daemon.request("_ai.localix/harnesses/refresh", &json!({}))?;
    ensure(same["result"]["changed"] == json!([]), || format!("{same}"))?;
    let home = daemon.home();
    executable(&home.bin().join("later-acp-agent"), "#!/bin/sh\nexit 0\n")?;
    let entries = json!([build("found-later", "Found later", "./bin/later-acp-agent")]);
    let cache = json!({ "url": "https://r.example/registry.json", "fetchedAt": "2026-11-28T00:00:00.000Z", "entries": entries, "icons": {} });
    std::fs::write(home.path().join("registry.cache.json"), cache.to_string())
        .map_err(failed("the cache"))?;
    let config = home.path().join("harnesses.toml");
    let mut harnesses = std::fs::read_to_string(&config).map_err(failed("harnesses.toml"))?;
    harnesses.push_str("\n[[harness]]\nid = \"hidden-agent\"\ndisabled = true\n");
    std::fs::write(&config, harnesses).map_err(failed("harnesses.toml"))?;
    let found = daemon.request("_ai.localix/harnesses/refresh", &json!({}))?;
    ensure(found["result"]["changed"] == json!(["found-later"]), || {
        format!("{found}")
    })
}
