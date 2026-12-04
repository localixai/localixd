//! `localixd harness available | add | remove`: agents from the public ACP registry, installed as
//! data (`harnesses.installed.json`), never as code. What one becomes is `localixd-registry`'s:
//! a build checked against its SHA-256, or an npm package's tarball checked against its SHA-512
//! and run with the person's `node` (`npm.rs`); nothing runs unchecked. This reads and writes the
//! daemon's folder and says what happened. The daemon has no harness of its own (D1): every one
//! it runs is added here or written in `harnesses.toml`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use localixd_config::icon::check_icon;
use localixd_config::json::Installed;
use localixd_contracts::ids::HarnessId;
use localixd_harness::definition::{EnvName, HarnessDefinition, Icon};
use localixd_registry::Entry;
use localixd_registry::definition::{InstallPlan, definition_for};

use crate::install::{InstallError, Limits, install_binary};
use crate::listing::failed;
use crate::progress::Progress;
use crate::registry::{RegistryError, Source, fetch_icon, refresh, this_platform};

/// Why a command of the group failed.
#[derive(Debug, thiserror::Error)]
pub enum AddError {
    /// Why the change was refused, said to the person as it is.
    #[error("{0}")]
    Refused(String),
    /// The daemon's folder or a runtime could not be had.
    #[error(transparent)]
    Boot(#[from] crate::boot::BootError),
    /// A change tried and failed on the person's files (`harnesses.toml`).
    #[error("{0}")]
    Failed(String),
    /// The registry could not be read.
    #[error(transparent)]
    Registry(#[from] RegistryError),
    /// The build could not be installed.
    #[error(transparent)]
    Install(#[from] InstallError),
    /// `harnesses.installed.json` could not be read or written.
    #[error("{}: {source}", .path.display())]
    Installed {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// No runtime could be made.
    #[error("the runtime: {0}")]
    Runtime(#[source] std::io::Error),
}

/// The group's three commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Added {
    /// Every agent the registry lists, and how each would run here.
    Available,
    /// One of them added.
    Add {
        /// Its registry id.
        id: String,
        /// Install it again.
        force: bool,
    },
    /// An added one taken away: a whole entry of `harnesses.toml`, or an agent of the registry with
    /// its download (`defined::remove`, the path `harnesses/remove` takes).
    Remove {
        /// Its id.
        id: String,
    },
}

/// Runs `command` on a runtime of its own; its exit code.
pub fn run(command: &Added) -> ExitCode {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let outcome = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(AddError::Runtime)
        .and_then(|runtime| {
            let home = crate::boot::home(&env)?;
            runtime.block_on(async {
                match command {
                    Added::Available => available(&home, &env).await,
                    Added::Add { id, force } => {
                        let watching = crate::progress::watch(&env);
                        let added = add(
                            &home,
                            id,
                            *force,
                            &env,
                            Limits::default(),
                            watching.progress(),
                        )
                        .await;
                        watching.finish().await;
                        added.map(|added| added.report)
                    }
                    Added::Remove { id } => crate::defined::remove_named(&home, id),
                }
            })
        });
    match outcome {
        Ok(text) => {
            // A reader that stopped early (`| head`) is not a failure of the command.
            drop(std::io::stdout().write_all(text.as_bytes()));
            ExitCode::SUCCESS
        }
        Err(error) => failed(&error),
    }
}

fn installed_path(home: &Path) -> PathBuf {
    home.join("harnesses.installed.json")
}

fn agents(home: &Path) -> PathBuf {
    home.join("agents")
}

/// `harnesses.installed.json`, the agents added from the registry; none when it is absent.
///
/// # Errors
/// [`AddError::Installed`] when it cannot be read or does not parse.
pub(crate) fn read_installed(home: &Path) -> Result<Installed, AddError> {
    let path = installed_path(home);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Installed::default());
        }
        Err(source) => {
            return Err(AddError::Installed {
                path,
                source: Box::new(source),
            });
        }
    };
    Installed::parse(&text).map_err(|source| AddError::Installed {
        path,
        source: Box::new(source),
    })
}

fn write_installed(home: &Path, definitions: Vec<HarnessDefinition>) -> Result<(), AddError> {
    let path = installed_path(home);
    let failed = |source: Box<dyn std::error::Error + Send + Sync>| AddError::Installed {
        path: path.clone(),
        source,
    };
    let text = Installed::new(definitions)
        .and_then(|installed| installed.print())
        .map_err(|error| failed(Box::new(error)))?;
    localixd_fs::builds::replace_private(&path, text.as_bytes())
        .map_err(|error| failed(Box::new(error)))
}

mod available;
mod npm;

pub use available::{available, registry_agents};

/// The registry's agents, fetched now and kept as the cache, so the daemon finds the agents
/// already installed here from it at its next start.
async fn entries(source: &Source, home: &Path) -> Result<Vec<Entry>, AddError> {
    let (cache, refused) = refresh(source, home).await?;
    if !refused.is_empty() {
        drop(writeln!(
            std::io::stderr(),
            "{} registry entries could not be read and are left out",
            refused.len()
        ));
    }
    Ok(cache.entries)
}

/// Why `id` may not be installed now.
fn refusal(id: &str, installed: &Installed, force: bool) -> Option<String> {
    if HarnessId::try_from(id.to_owned()).is_err() {
        return Some(format!(
            "{id} is not an agent id (lowercase letters, digits, dashes)"
        ));
    }
    let added = installed
        .definitions()
        .iter()
        .any(|definition| definition.id.as_str() == id);
    (!force && added).then(|| format!("{id} is already added; --force installs it again"))
}

/// The registry's icon, kept only when it is a plain SVG drawing (S5).
async fn icon_of(source: &Source, entry: &Entry, notes: &mut Vec<String>) -> Option<Icon> {
    let (icon, note) = fetch_icon(source, entry).await;
    notes.extend(note);
    let icon = icon?;
    if let Err(problem) = check_icon(&icon) {
        notes.push(format!("its icon {problem}, so it is not kept"));
        return None;
    }
    Icon::try_from(icon).ok()
}

/// Removes the builds of `id` other than `keep` (a version folder), or all of them.
fn prune_builds(agents: &Path, id: &str, keep: Option<&str>) {
    let dir = agents.join(id);
    for version in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if keep != Some(version.file_name().to_string_lossy().as_ref()) {
            localixd_fs::builds::remove_all(&version.path());
        }
    }
    if keep.is_none() {
        localixd_fs::builds::remove_all(&dir);
    }
}

fn report(kind: &str, definition: &HarnessDefinition, entry: &Entry, notes: &[String]) -> String {
    let id = &definition.id;
    let argv = serde_json::to_string(&definition.argv).unwrap_or_default();
    let mut text = format!(
        "added {id} {} ({kind})\n  argv: {argv}\n",
        entry.version.as_str()
    );
    if let Some(env) = &definition.env {
        let names: Vec<&str> = env.keys().map(EnvName::as_str).collect();
        let _ = writeln!(text, "  env from the registry: {}", names.join(", "));
    }
    for note in notes {
        let _ = writeln!(text, "  note: {note}");
    }
    let _ = write!(
        text,
        "\nIt gets only PATH, HOME, the locale and proxies from your environment.\n\
         To pass more (an API key it reads, say), add to harnesses.toml:\n\n  [[harness]]\n  id = \"{id}\"\n  extends = \"{id}\"\n  \
         passEnv = [\"NAME_IT_READS\"]\n\nThen: localixd harness check {id}\n"
    );
    text
}

/// What `add` did: the report for the person, and the notes in it, one each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedAgent {
    /// What to tell the person, in full.
    pub report: String,
    /// What they should know of it.
    pub notes: Vec<String>,
}

/// Installs the registry's agent `id` as a harness of this daemon.
///
/// # Errors
/// [`AddError`] when it may not be added, the registry cannot be read, or its build cannot be
/// installed.
pub async fn add(
    home: &Path,
    id: &str,
    force: bool,
    env: &BTreeMap<String, String>,
    limits: Limits,
    progress: &Progress,
) -> Result<AddedAgent, AddError> {
    let installed = read_installed(home)?;
    if let Some(refused) = refusal(id, &installed, force) {
        return Err(AddError::Refused(refused));
    }
    let source = Source::from_env(env);
    let entries = progress
        .step("Reading the ACP registry", entries(&source, home))
        .await?;
    let root = agents(home);
    let entry = entries
        .into_iter()
        .find(|candidate| candidate.id == id)
        .ok_or_else(|| {
            AddError::Refused(format!(
                "the registry lists no agent {id}; localixd harness available"
            ))
        })?;
    let folder = root.to_string_lossy();
    let plan = definition_for(&entry, this_platform(), &folder)
        .map_err(|error| AddError::Refused(error.to_string()))?;
    let kind = plan.kind();
    let mut notes = plan.notes().to_vec();
    let build = match plan {
        InstallPlan::Binary(build) => *build,
        InstallPlan::Npm { package, .. } => {
            let found = npm::npm_build(&entry, &package, &source, env, &folder);
            let label = format!("Finding {} {} on npm", entry.name, entry.version.as_str());
            progress.step(label, found).await?
        }
    };
    notes.extend(build.notes.iter().cloned());
    let mut definition = install_binary(&build, &source.client, limits, env, progress).await?;
    let icon = progress.step("Fetching its icon", async {
        Ok::<_, AddError>(icon_of(&source, &entry, &mut notes).await)
    });
    if let Some(icon) = icon.await? {
        definition.icon = Some(icon);
    }
    keep(home, &installed, definition.clone())?;
    let version = Path::new(&build.dir)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    prune_builds(&root, id, version.as_deref());
    let report = report(kind, &definition, &entry, &notes);
    Ok(AddedAgent { report, notes })
}

/// `definition` written into the installed file in place of any of its id.
fn keep(home: &Path, installed: &Installed, definition: HarnessDefinition) -> Result<(), AddError> {
    let mut kept: Vec<HarnessDefinition> = installed
        .definitions()
        .iter()
        .filter(|each| each.id != definition.id)
        .cloned()
        .collect();
    kept.push(definition);
    write_installed(home, kept)
}

/// Takes an added harness out of the installed file, and its builds off the disk.
///
/// # Errors
/// [`AddError::Refused`] when `id` was not added.
pub fn remove(home: &Path, id: &str) -> Result<String, AddError> {
    if HarnessId::try_from(id.to_owned()).is_err() {
        return Err(AddError::Refused(format!("{id} is not an agent id")));
    }
    let installed = read_installed(home)?;
    if !installed
        .definitions()
        .iter()
        .any(|definition| definition.id.as_str() == id)
    {
        return Err(AddError::Refused(format!(
            "{id} was not added; localixd harnesses lists what there is"
        )));
    }
    let kept = installed
        .definitions()
        .iter()
        .filter(|each| each.id.as_str() != id)
        .cloned()
        .collect();
    write_installed(home, kept)?;
    prune_builds(&agents(home), id, None);
    Ok(format!("removed {id}\n"))
}
