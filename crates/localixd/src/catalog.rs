//! The harnesses checked against this machine again, on a client's ask
//! (`_ai.localix/harnesses/refresh`), never on a timer: the registry fetched again and kept as the
//! cache, then every source read and every command and version checked as at boot
//! (`boot::harnesses`), so an agent installed since is found. A registry that cannot be fetched
//! leaves its cache, and the agents are found from it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use localixd_core::{HarnessEntry, Level, Log};

use crate::boot;
use crate::log::Logger;
use crate::registry::{self, Source};

/// What a check needs, as the daemon started: its folder and its environment.
#[derive(Debug)]
pub struct Catalog {
    home: PathBuf,
    env: BTreeMap<String, String>,
    log: Logger,
}

impl Catalog {
    /// The catalog of the daemon whose folder is `home`.
    #[must_use]
    pub fn new(home: PathBuf, env: BTreeMap<String, String>, log: Logger) -> Arc<Self> {
        Arc::new(Self { home, env, log })
    }
}

/// Every harness checked now, as the core keeps them; or why the check could not be made. With
/// `network` (a client's refresh) the registry is fetched again first; without (a change heard
/// in an install folder) the agents are found from its cache.
///
/// # Errors
/// Why not, in words: no catalog given yet, or a source that no longer reads.
pub async fn check(
    catalog: Option<Arc<Catalog>>,
    network: bool,
) -> Result<Vec<HarnessEntry>, String> {
    let Some(catalog) = catalog else {
        return Err("the daemon's harnesses are not set up".to_owned());
    };
    let fetched = if network {
        registry::refresh(&Source::from_env(&catalog.env), &catalog.home)
            .await
            .map(drop)
    } else {
        Ok(())
    };
    if let Err(error) = fetched {
        catalog.log.write(
            &Log::new(Level::Warn, "registry.refresh_failed").with("error", error.to_string()),
        );
    }
    let found = boot::harnesses(&catalog.home, &catalog.env)
        .await
        .map_err(|error| error.to_string())?;
    Ok(found.resolved.iter().map(boot::entry).collect())
}
