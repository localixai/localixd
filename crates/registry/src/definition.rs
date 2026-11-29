//! What a registry entry becomes on this machine, never anything run unchecked: a build for this
//! platform when it carries a SHA-256 to verify, else its npm package, whose tarball is checked
//! against the SHA-512 integrity npm gives for that one version (`crate::npm`) and run with the
//! person's own `node`. Nothing runs through `npx` or `uvx`: a package manager that resolves at
//! run time runs code no digest pinned. A package only on the Python index is refused
//! ([`PlanError::PythonOnly`]). No `passEnv`: an added agent sees only the base environment until
//! the person names more.

use localixd_contracts::ids::HarnessId;
use localixd_harness::definition::HarnessDefinition;
use serde_json::{Map, Value, json};

use crate::archive::{ArchiveError, archive_kind};
use crate::entry::{Entry, Env, Platform, Sha256, Target};
use crate::names::{SpecError, quoted};
use crate::npm::{NpmDependencies, NpmPackage, Sha512};
use crate::path::{is_absolute, normalize, resolve};

/// The digest a download is pinned to before it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildDigest {
    /// A build's SHA-256, as the ACP registry gives it.
    Sha256(Sha256),
    /// An npm tarball's SHA-512, as its version document's integrity gives it.
    Sha512(Sha512),
}

/// A build to download: where it goes and what it becomes. Made only for a build with a
/// checksum, so a download without one cannot be asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryPlan {
    /// What the harness is once the build is in place; `argv[0]` the command there.
    pub definition: HarnessDefinition,
    /// The build.
    pub target: Target,
    /// The digest the download must match.
    pub digest: BuildDigest,
    /// `<installRoot>/<id>/<version>`, where the build is unpacked.
    pub dir: String,
    /// What was passed over, said to the person.
    pub notes: Vec<String>,
    /// For an npm package, the dependencies `npm install` adds beside it before it is in place.
    pub dependencies: Option<NpmDependencies>,
}

/// How an entry runs here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallPlan {
    /// A build to download, pinned to its SHA-256 (boxed: a plan is made once per `add`).
    Binary(Box<BinaryPlan>),
    /// An npm package: its version document is read next, for the tarball and the SHA-512 it is
    /// pinned to ([`crate::npm::parse_release`]), which make it a build ([`crate::npm::node_plan`]).
    Npm {
        /// The package, pinned to the entry's version.
        package: NpmPackage,
        /// What was passed over.
        notes: Vec<String>,
    },
}

impl InstallPlan {
    /// How it is installed, as `localixd harness add` and `available` say it.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Binary(_) => "build, SHA-256 checked",
            Self::Npm { .. } => "npm package, SHA-512 checked, run with node",
        }
    }

    /// What was passed over.
    #[must_use]
    pub fn notes(&self) -> &[String] {
        match self {
            Self::Npm { notes, .. } => notes,
            Self::Binary(plan) => &plan.notes,
        }
    }
}

/// Why an entry cannot be installed here.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    /// Its id is not a harness id.
    #[error("registry id {} is not a harness id", quoted(.0))]
    NotHarnessId(String),
    /// The install folder is relative.
    #[error("the install folder must be an absolute path")]
    RelativeRoot,
    /// Its build is an installer.
    #[error(transparent)]
    Archive(#[from] ArchiveError),
    /// Its command climbs out of its folder.
    #[error("its command {} is outside its own folder", quoted(.0))]
    CommandOutside(String),
    /// Its package spec is not taken.
    #[error(transparent)]
    Spec(#[from] SpecError),
    /// It is only a Python package. uvx resolves its dependencies at run time against version
    /// ranges, with no hash anyone pinned; uv checks hashes only for a fully pinned list
    /// (`--require-hashes`), which the registry does not give and a resolution here would take
    /// from the same index it then checks against.
    #[error(
        "{id} is only a Python package run by uvx, which resolves its dependencies when it runs \
         with no pinned hash; localixd runs nothing unchecked, so install it yourself and add it \
         to harnesses.toml"
    )]
    PythonOnly {
        /// Its id.
        id: String,
    },
    /// Nothing of it runs here.
    #[error("{id} cannot be installed here: {why}, and no npm package")]
    NotHere {
        /// Its id.
        id: String,
        /// Why its build is not used.
        why: String,
    },
    /// What it would become is not a definition the daemon takes.
    #[error("{0}")]
    Definition(String),
}

/// What a harness made from an entry says of itself, and the environment the registry gives it:
/// the description cut at 400 characters, as JavaScript counts them.
pub(crate) fn base(entry: &Entry, env: Option<&Env>) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("id".to_owned(), json!(entry.id));
    map.insert("name".to_owned(), json!(entry.name));
    map.insert(
        "description".to_owned(),
        json!(js_prefix(&entry.description, 400)),
    );
    if let Some(env) = env.filter(|env| !env.is_empty()) {
        map.insert("env".to_owned(), json!(env));
    }
    map
}

/// The longest start of `text` of at most `units` UTF-16 code units, never splitting a character.
fn js_prefix(text: &str, units: usize) -> &str {
    let mut count = 0usize;
    for (at, c) in text.char_indices() {
        count = count.saturating_add(c.len_utf16());
        if count > units {
            return text.get(..at).unwrap_or(text);
        }
    }
    text
}

/// `map` with `argv` (and `requires`, when given), read as a definition.
pub(crate) fn definition(
    mut map: Map<String, Value>,
    argv: &[String],
    requires: Option<&str>,
) -> Result<HarnessDefinition, PlanError> {
    map.insert("argv".to_owned(), json!(argv));
    if let Some(command) = requires {
        map.insert("requires".to_owned(), json!([{ "command": command }]));
    }
    serde_json::from_value(Value::Object(map))
        .map_err(|error| PlanError::Definition(error.to_string()))
}

fn binary_plan(
    entry: &Entry,
    target: &Target,
    digest: &Sha256,
    root: &str,
    notes: Vec<String>,
) -> Result<InstallPlan, PlanError> {
    archive_kind(&target.archive)?;
    let dir = normalize(&format!("{root}/{}/{}", entry.id, entry.version.as_str()));
    let command = resolve(&dir, &target.cmd);
    let within = command
        .strip_prefix(dir.as_str())
        .is_some_and(|rest| rest.len() > 1 && rest.starts_with('/'));
    if !within {
        return Err(PlanError::CommandOutside(target.cmd.clone()));
    }
    let mut argv = vec![command];
    argv.extend(target.args.iter().flatten().cloned());
    let definition = definition(base(entry, target.env.as_ref()), &argv, None)?;
    Ok(InstallPlan::Binary(Box::new(BinaryPlan {
        definition,
        target: target.clone(),
        digest: BuildDigest::Sha256(digest.clone()),
        dir,
        notes,
        dependencies: None,
    })))
}

/// The harness `entry` becomes on `platform`, its builds unpacked under `install_root`. Its id
/// is the registry's.
///
/// # Errors
/// [`PlanError`] when its id is not a harness id, the root is relative, its npm spec is not
/// pinned, it is only a Python package, or nothing of it can run here.
pub fn definition_for(
    entry: &Entry,
    platform: Option<Platform>,
    install_root: &str,
) -> Result<InstallPlan, PlanError> {
    if HarnessId::try_from(entry.id.clone()).is_err() {
        return Err(PlanError::NotHarnessId(entry.id.clone()));
    }
    if !is_absolute(install_root) {
        return Err(PlanError::RelativeRoot);
    }
    let mut notes = Vec::new();
    let target = entry.binary_for(platform);
    if let Some(target) = target
        && let Some(digest) = &target.sha256
    {
        return binary_plan(entry, target, digest, install_root, notes);
    }
    match (target, platform) {
        (Some(_), Some(platform)) => {
            notes.push(format!(
                "its {platform} build has no checksum, so it is not used"
            ));
        }
        (None, Some(platform)) if glibc_of(entry, platform).is_some() => {
            notes.push("it has no musl build, and a glibc build may not run here".to_owned());
        }
        (Some(_) | None, _) => {}
    }
    if let Some(package) = NpmPackage::of(entry)? {
        return Ok(InstallPlan::Npm { package, notes });
    }
    if entry.distribution.uvx.is_some() {
        return Err(PlanError::PythonOnly {
            id: entry.id.clone(),
        });
    }
    let why = notes.first().cloned().unwrap_or_else(|| {
        let here = platform.map_or_else(
            || "this machine".to_owned(),
            |platform| platform.to_string(),
        );
        format!("it has no build for {here}")
    });
    Err(PlanError::NotHere {
        id: entry.id.clone(),
        why,
    })
}

/// The glibc build a musl machine must not fall back to, when the entry has one.
fn glibc_of(entry: &Entry, platform: Platform) -> Option<&Target> {
    entry.binary_for(platform.glibc_of_musl())
}
