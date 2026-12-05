//! The daemon's start: its folder, the harnesses of every source merged and checked against this
//! machine (commands found on PATH, versions asked once each, all at once), the store opened, and
//! the core's [`Boot`] made from them. Every read of the machine is here or in the adapters it
//! calls; what the answers mean is `localixd-config`'s.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use localixd_config::daemon::{DaemonSettings, IdleMinutes};
use localixd_config::harnesses::UserConfig;
use localixd_config::json::Installed;
use localixd_config::merge::{Sources, merge_definitions};
use localixd_config::probe::{commands_to_find, versions_to_ask};
use localixd_config::resolve::{HarnessState, Machine, ResolvedHarness, resolve_harnesses};
use localixd_contracts::ext::harnesses::HarnessSummary;
use localixd_core::{Boot, HarnessEntry, Launch};

use crate::probes::Probes;

/// Why the daemon could not start.
#[derive(Debug, thiserror::Error)]
pub enum BootError {
    /// Its folder could not be made private.
    #[error("{}: {source}", path.display())]
    Home {
        /// The folder.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: std::io::Error,
    },
    /// A configuration file could not be read.
    #[error("{}: {source}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: std::io::Error,
    },
    /// A configuration file says something the daemon does not take.
    #[error("{}: {source}", path.display())]
    Config {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        #[source]
        source: localixd_config::ConfigError,
    },
    /// The harnesses' sources do not merge.
    #[error("harnesses: {0}")]
    Merge(#[from] localixd_config::MergeError),
    /// The store could not be opened.
    #[error("the store: {0}")]
    Store(#[from] localixd_store::Error),
}

/// The daemon's own folder (`LOCALIXD_HOME`, else `~/.localixd`), made and kept 0700.
///
/// # Errors
/// [`BootError::Home`] when it cannot be made or made private.
pub fn home(env: &BTreeMap<String, String>) -> Result<PathBuf, BootError> {
    let path = env.get("LOCALIXD_HOME").map_or_else(
        || Path::new(env.get("HOME").map_or("/", String::as_str)).join(".localixd"),
        PathBuf::from,
    );
    let failed = |source| BootError::Home {
        path: path.clone(),
        source,
    };
    std::fs::create_dir_all(&path).map_err(failed)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).map_err(failed)?;
    Ok(path)
}

/// A file's text, none when it is not there.
fn optional(path: &Path) -> Result<Option<String>, BootError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(BootError::Read {
            path: path.to_owned(),
            source,
        }),
    }
}

/// `daemon.toml`: where `serve` listens, its link and how long an unused harness runs; an absent
/// file says the defaults.
///
/// # Errors
/// [`BootError::Read`] when the file cannot be read, [`BootError::Config`] when it does not parse.
pub fn daemon_settings(home: &Path) -> Result<DaemonSettings, BootError> {
    let path = home.join("daemon.toml");
    let text = optional(&path)?.unwrap_or_default();
    DaemonSettings::parse(&text).map_err(|source| BootError::Config { path, source })
}

/// How long a harness process nothing holds keeps running, as `settings` say.
#[must_use]
pub fn harness_idle_ms(settings: &DaemonSettings) -> u64 {
    settings
        .harnesses
        .idle_minutes
        .map_or(localixd_core::harnesses::IDLE_MS, IdleMinutes::millis)
}

/// Where each harness is asked what a session of it would offer before any session
/// (`Boot::learn_in`): the person's home by its real path, a folder that is always there and
/// holds no project, so no project's own settings or hooks take part; none when `daemon.toml`
/// says `[harnesses] learn = false`, or there is no such folder, or it is the daemon's own (S2).
#[must_use]
pub fn learn_in(
    settings: &DaemonSettings,
    env: &BTreeMap<String, String>,
    home: &Path,
) -> Option<String> {
    if !settings.harnesses.learn.unwrap_or(true) {
        return None;
    }
    let person = std::fs::canonicalize(env.get("HOME")?).ok()?;
    let own = std::fs::canonicalize(home).ok();
    (person.is_dir() && own.as_deref() != Some(person.as_path()))
        .then(|| person.to_string_lossy().into_owned())
}

/// The core's start: every harness resolved against this machine.
///
/// # Errors
/// [`BootError`] when a configuration file cannot be read or does not parse, or the sources do
/// not merge.
pub async fn boot(
    home: &Path,
    env: &BTreeMap<String, String>,
    probes: &mut Probes,
) -> Result<Boot, BootError> {
    let Harnesses {
        resolved,
        default_harness,
    } = harnesses_with(home, env, probes).await?;
    Ok(Boot {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        harnesses: resolved.iter().map(entry).collect(),
        default_harness,
        // `daemon.toml`'s, filled in by `serve`, which reads that file once for its listeners too.
        harness_idle_ms: localixd_core::harnesses::IDLE_MS,
        seed: seed(),
        wall_ms: wall_ms(),
        // The shell's own reads, filled in by `serve` once the store and `access.toml` are open.
        access: localixd_core::access::Settings::default(),
        facts: BTreeMap::new(),
        learn_in: None,
        // How each harness says its usage, from its definition's `limits`: in its `_meta`, or in
        // its program's answer, which runs with the base environment alone (S3).
        limits: resolved
            .iter()
            .filter_map(|harness| {
                let base = localixd_config::environment::harness_environment(env, &[]);
                let limits = crate::limits::limits(harness.limits.as_ref()?, &base)?;
                Some((harness.info.id.clone(), limits))
            })
            .collect(),
        // What the sessions read by path, from its definition's `unguardedModes` and `subagents`.
        rules: resolved
            .iter()
            .filter_map(|harness| Some((harness.info.id.clone(), crate::rules::rules(harness)?)))
            .collect(),
    })
}

/// The harnesses of every source, resolved against this machine, in their order, and the one
/// `harnesses.toml` names the default (`localixd harnesses` prints them; `boot` starts the core
/// from them).
#[derive(Debug, Clone)]
pub struct Harnesses {
    /// Every harness, as resolving left it.
    pub resolved: Vec<ResolvedHarness>,
    /// The default `harnesses.toml` names, when it names one.
    pub default_harness: Option<localixd_contracts::ids::HarnessId>,
}

/// Every harness resolved against this machine.
///
/// # Errors
/// As [`boot`].
pub async fn harnesses(
    home: &Path,
    env: &BTreeMap<String, String>,
) -> Result<Harnesses, BootError> {
    harnesses_with(home, env, &mut Probes::default()).await
}

/// [`harnesses`], with the versions `probes` kept from earlier checks.
///
/// # Errors
/// As [`boot`].
pub async fn harnesses_with(
    home: &Path,
    env: &BTreeMap<String, String>,
    probes: &mut Probes,
) -> Result<Harnesses, BootError> {
    let config_path = home.join("harnesses.toml");
    let config = match optional(&config_path)? {
        Some(text) => UserConfig::parse(&text).map_err(|source| BootError::Config {
            path: config_path,
            source,
        })?,
        None => UserConfig::default(),
    };
    let installed_path = home.join("harnesses.installed.json");
    let installed = match optional(&installed_path)? {
        Some(text) => Installed::parse(&text).map_err(|source| BootError::Config {
            path: installed_path,
            source,
        })?,
        None => Installed::default(),
    };
    // Found already installed here, from the registry's cache and with no network, each with
    // the registry's icon.
    let detected = crate::registry::detected_at_start(home, env).await;
    // Each known adapter's `limits`, `subagents` and the agent it runs (`bind`), from the built-in
    // data (D1), where its definition has none; the person's entries come after and may change
    // them.
    let adapters = localixd_registry::adapters::built_in();
    let installed = localixd_registry::adapters::ruled(&adapters, installed.definitions());
    let detected = localixd_registry::adapters::ruled(&adapters, &detected);
    let sources = Sources {
        config: &config,
        installed: &installed,
        detected: &detected,
    };
    let machine = machine(&merge_definitions(sources)?, env, probes).await;
    Ok(Harnesses {
        resolved: resolve_harnesses(sources, &machine)?,
        default_harness: config.default_harness().cloned(),
    })
}

/// The facts resolving reads: the environment, where each command is, what each version call
/// printed (`probes`: asked again only once its command's file changed).
async fn machine(
    definitions: &[localixd_harness::definition::HarnessDefinition],
    env: &BTreeMap<String, String>,
    probes: &mut Probes,
) -> Machine {
    let cwd = std::env::current_dir().unwrap_or_else(|_unknown| PathBuf::from("/"));
    let path = env.get("PATH").map(String::as_str);
    let found: BTreeMap<String, String> = commands_to_find(definitions)
        .into_iter()
        .filter_map(|command| {
            let at = localixd_fs::command::find_command(&command, path, &cwd)?;
            Some((command, at.to_string_lossy().into_owned()))
        })
        .collect();
    let asks = versions_to_ask(definitions, &found).into_iter().collect();
    let versions = probes.versions(asks, path_of(env)).await;
    Machine {
        env: env.clone(),
        found,
        versions,
    }
}

fn path_of(env: &BTreeMap<String, String>) -> &str {
    env.get("PATH").map_or("", String::as_str)
}

/// A resolved harness as the core keeps it: what clients are told, and how to start it when it
/// can run.
pub(crate) fn entry(resolved: &ResolvedHarness) -> HarnessEntry {
    let launch = match resolved.state {
        HarnessState::Ready | HarnessState::Outdated { .. } => Some(Launch {
            argv: resolved
                .argv
                .args()
                .iter()
                .map(|arg| arg.as_str().to_owned())
                .collect(),
            env: resolved.env.clone(),
        }),
        HarnessState::Missing { .. } | HarnessState::Unsupported { .. } => None,
    };
    let summary = HarnessSummary {
        id: resolved.info.id.clone(),
        name: resolved.info.name.as_str().to_owned(),
        description: resolved
            .info
            .description
            .as_ref()
            .map(|text| text.as_str().to_owned()),
        icon: resolved
            .info
            .icon
            .as_ref()
            .map(|icon| icon.as_str().to_owned()),
        state: resolved.state.kind(),
        source: resolved.source,
    };
    HarnessEntry {
        summary,
        launch,
        sessions_dir: resolved.sessions_dir.clone(),
        checked: checked(resolved),
    }
}

/// What decided the harness's state, and whether `harnesses/remove` takes it away, as
/// `_ai.localix/harnesses/list` tells it.
fn checked(resolved: &ResolvedHarness) -> localixd_core::Checked {
    let removable = resolved.removable;
    let Some(checked) = &resolved.checked else {
        return localixd_core::Checked {
            removable,
            set_env: resolved.set_env.clone(),
            ..localixd_core::Checked::default()
        };
    };
    localixd_core::Checked {
        command: Some(checked.command.clone()),
        found: checked.found.clone().map(String::from),
        tested: checked.tested.clone().map(String::from),
        install: checked.install.clone().map(String::from),
        upgrade: checked.upgrade.clone().map(String::from),
        url: checked.url.clone().map(String::from),
        removable,
        set_env: resolved.set_env.clone(),
    }
}

/// The wall clock now, in milliseconds since the Unix epoch: the core's moment zero, taken as
/// boot ends, just before the shell starts its own clock.
fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// A seed from the system's entropy, without a vendor: std's hasher keys are drawn from it once
/// per process (`RandomState`), and hashing the moment mixes in the time.
fn seed() -> u64 {
    use std::hash::BuildHasher as _;
    let moment = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    std::collections::hash_map::RandomState::new().hash_one(moment)
}
