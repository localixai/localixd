//! The harnesses made ready before anyone asks, as part of every check of the machine
//! (`crate::catalog`: the daemon's start, a change heard in a `PATH` or install folder, a client's
//! refresh), so one check runs at a time and nothing is installed twice. The registry is fetched
//! when it was never kept (detection finds agents from it), when a client refreshes, and when the
//! kept one is older than [`REGISTRY_MAX_AGE`] as a check reads it: fresh at use, never on a
//! timer. Then each adapter of an agent on PATH (`localixd_registry::adapters`) is installed when
//! it is not here, or upgraded when its npm package is behind the registry's version, as its own
//! instructions install it (`npm install -g`, `warm/npm.rs`), with the person's npm, else a
//! Node.js of the daemon's own (`crate::node`). Detection then finds it on PATH. Every step is
//! reported as it moves (`warm/report.rs`). `daemon.toml`'s `[harnesses] adapters = false` turns
//! the installs off. A failure is reported and logged and leaves the rest as it was.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime};

use localixd_config::icon::check_icon;
use localixd_contracts::ext::harnesses::PreparingKind;
use localixd_contracts::ids::HarnessId;
use localixd_core::{Level, Log};
use localixd_registry::Entry;
use localixd_registry::adapters::{self, Adapter, Here, Job};
use localixd_registry::cache::CachedIcon;

use crate::adapters::Mailbox;
use crate::log::Logger;
use crate::probes::Probes;
use crate::registry::{self, Source};

mod npm;
pub(crate) mod report;

use report::Report;

/// How old the kept registry may be when a check reads it: past this, it is fetched again.
pub const REGISTRY_MAX_AGE: Duration = Duration::from_hours(1);

/// What a warm-up is given: the daemon's folder and environment, its log, and where its report
/// goes (the core's mailbox; none for a check run outside the daemon).
#[derive(Debug, Clone, Copy)]
pub struct Warm<'a> {
    /// The daemon's folder.
    pub home: &'a Path,
    /// Its environment, PATH widened (`node::widen`).
    pub env: &'a BTreeMap<String, String>,
    /// Its log.
    pub log: Logger,
    /// Where each step is reported.
    pub mailbox: Option<&'a Mailbox>,
}

/// Warms the harnesses: the registry fetched when `network`, never kept, or stale, then the
/// adapters of the built-in list installed or upgraded.
pub async fn warm(given: Warm<'_>, network: bool, probes: &mut Probes) {
    warm_with(given, network, &adapters::built_in(), probes).await;
}

/// [`warm`] with the adapters of `list`.
pub async fn warm_with(given: Warm<'_>, network: bool, list: &[Adapter], probes: &mut Probes) {
    let mut report = Report::new(given.mailbox);
    let (entries, fetched) = entries(given, network, &mut report).await;
    if !entries.is_empty() && wanted_by_settings(given.home) {
        install(given, list, &entries, probes, &mut report).await;
    }
    if fetched {
        icons(given).await;
    }
    report.finish().await;
}

/// The registry's entries, fetched when asked, never kept, or stale, and whether this fetched
/// them; a first fetch is a step of the report (a person waits on it), a later one is not.
async fn entries(given: Warm<'_>, network: bool, report: &mut Report<'_>) -> (Vec<Entry>, bool) {
    let Warm { home, env, log, .. } = given;
    let cached = registry::read_cache(home);
    let first = cached.is_none();
    if !(network || first || stale(home)) {
        return (cached.map_or_else(Vec::new, |cache| cache.entries), false);
    }
    let step = first.then(|| report.add(PreparingKind::Registry, None, None, None));
    if let Some(step) = step {
        report.run(step).await;
    }
    let fetched = registry::refresh(&Source::from_env(env), home).await;
    let ended = fetched.as_ref().map(drop).map_err(ToString::to_string);
    if let Err(error) = &ended {
        log.write(&Log::new(Level::Warn, "registry.refresh_failed").with("error", error));
    }
    if let Some(step) = step {
        report.end(step, ended).await;
    }
    match fetched {
        Ok((cache, _refused)) => (cache.entries, true),
        Err(_failed) => (cached.map_or_else(Vec::new, |cache| cache.entries), false),
    }
}

/// The icons of the agents found here that the kept registry holds none for, fetched and kept
/// with it, so detection gives each found agent its icon. Only after the registry was fetched:
/// a machine without the network never waits on an icon. One that fails costs that icon, said
/// in the log, never the harness; it is asked again at the next fetch.
async fn icons(given: Warm<'_>) {
    let Warm { home, env, log, .. } = given;
    let Some(mut cache) = registry::read_cache(home) else {
        return;
    };
    let found = registry::detect(&cache.entries, &registry::machine(home, env)).await;
    let missing: Vec<Entry> = cache.icons_missing(&found).into_iter().cloned().collect();
    if missing.is_empty() {
        return;
    }
    let source = Source::from_env(env);
    let fetched = futures::future::join_all(missing.iter().map(|entry| icon_of(&source, entry)));
    for (entry, kept) in missing.iter().zip(fetched.await) {
        match kept {
            Ok(icon) => drop(cache.icons.insert(entry.id.clone(), icon)),
            Err(why) => log.write(
                &Log::new(Level::Warn, "registry.icon_not_kept")
                    .with("harness", &entry.id)
                    .with("error", &why),
            ),
        }
    }
    if let Err(error) = registry::write_cache(home, &cache) {
        log.write(
            &Log::new(Level::Warn, "registry.icons_not_written").with("error", error.to_string()),
        );
    }
}

/// `entry`'s icon fetched, kept only as a plain drawing (S5), or why not.
async fn icon_of(source: &Source, entry: &Entry) -> Result<CachedIcon, String> {
    let Some(from) = entry.icon.clone() else {
        return Err("it has no icon".to_owned());
    };
    match registry::fetch_icon(source, entry).await {
        (Some(svg), _) => match check_icon(&svg) {
            Ok(()) => Ok(CachedIcon { from, svg }),
            Err(problem) => Err(format!("its icon {problem}, so it is not kept")),
        },
        (None, note) => Err(note.unwrap_or_else(|| "its icon was not fetched".to_owned())),
    }
}

/// Whether the kept registry is older than [`REGISTRY_MAX_AGE`].
fn stale(home: &Path) -> bool {
    let written = std::fs::metadata(home.join(localixd_registry::cache::REGISTRY_CACHE_FILE))
        .and_then(|file| file.modified());
    written.map_or(true, |written| {
        SystemTime::now()
            .duration_since(written)
            .is_ok_and(|age| age > REGISTRY_MAX_AGE)
    })
}

/// Whether `daemon.toml` lets the daemon install adapters: yes unless it says `adapters = false`
/// (a file that cannot be read is said where it is read for the listeners, and says yes here).
fn wanted_by_settings(home: &Path) -> bool {
    crate::boot::daemon_settings(home)
        .map_or(true, |settings| settings.harnesses.adapters.unwrap_or(true))
}

/// Installs or upgrades each adapter of `list` the plan names, each a step of `report`.
async fn install(
    given: Warm<'_>,
    list: &[Adapter],
    entries: &[Entry],
    probes: &mut Probes,
    report: &mut Report<'_>,
) {
    let Warm { home, env, log, .. } = given;
    let Some(here) = here(home, env, list, probes).await else {
        return;
    };
    let path = env.get("PATH").map(String::as_str);
    let on_path = |command: &str| localixd_fs::command::find_command(command, path, home).is_some();
    let jobs = adapters::plan(list, entries, &here, on_path);
    if jobs.is_empty() {
        return;
    }
    let found = localixd_fs::command::find_command("npm", path, home);
    let runtime = found.is_none().then(|| {
        report.add(
            PreparingKind::Runtime,
            None,
            Some("Node.js".to_owned()),
            None,
        )
    });
    let steps: Vec<(Job<'_>, usize)> = (jobs.into_iter())
        .map(|job| (job, step_of(&job, report)))
        .collect();
    let npm = match (found, runtime) {
        (Some(npm), _) => npm,
        (None, step) => {
            let step = step.unwrap_or_default();
            report.run(step).await;
            match crate::node::npm(home, env).await {
                Ok(npm) => {
                    report.end(step, Ok(())).await;
                    npm
                }
                Err(error) => {
                    let why = error.to_string();
                    log.write(&Log::new(Level::Warn, "adapters.no_npm").with("error", &why));
                    report.fail_waiting(&format!("no npm: {why}"));
                    report.end(step, Err(why)).await;
                    return;
                }
            }
        }
    };
    for (job, step) in steps {
        report.run(step).await;
        let spec = adapters::spec(job.adapter(), job.entry());
        let ended = npm::global(&npm, &spec, home, env).await;
        let said = match &ended {
            Ok(()) => Log::new(Level::Info, "adapter.installed"),
            Err(why) => Log::new(Level::Warn, "adapter.not_installed").with("error", why),
        };
        log.write(
            &said
                .with("harness", &job.adapter().harness)
                .with("package", &spec),
        );
        report.end(step, ended).await;
    }
}

/// The report's step for `job`: its harness, the registry's name and version.
fn step_of(job: &Job<'_>, report: &mut Report<'_>) -> usize {
    let entry = job.entry();
    report.add(
        PreparingKind::Adapter,
        HarnessId::try_from(entry.id.clone()).ok(),
        Some(entry.name.clone()),
        Some(entry.version.as_str().to_owned()),
    )
}

/// Every harness here by id, with the version of the adapter's npm package for those of `list`
/// that run from one; none when the harnesses cannot be read.
async fn here(
    home: &Path,
    env: &BTreeMap<String, String>,
    list: &[Adapter],
    probes: &mut Probes,
) -> Option<BTreeMap<String, Here>> {
    let found = crate::boot::harnesses_with(home, env, probes).await.ok()?;
    let mut here = BTreeMap::new();
    for harness in &found.resolved {
        let id = harness.info.id.as_str().to_owned();
        let adapter = list.iter().find(|adapter| adapter.harness == id);
        let package = match (adapter, &harness.checked) {
            (Some(adapter), Some(checked)) => {
                npm::package_version(Path::new(&checked.command), &adapter.package).await
            }
            _ => None,
        };
        here.insert(id, Here { package });
    }
    Some(here)
}
