//! The harnesses checked against this machine again, on the events the core asks one for (the
//! daemon's start, a change heard in a `PATH` or install folder, a harness that did not start, a
//! client's refresh), never on a timer, one at a time: first the warm-up (`crate::warm`: the
//! registry kept fresh, the adapters of the agents on PATH installed or upgraded, each step
//! reported), then every source read and every command checked as at boot (`boot::harnesses`).
//! The versions the commands printed are kept between checks (`crate::probes`), so a check runs
//! no process for a command whose file did not change.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use localixd_core::HarnessEntry;
use tokio::sync::Mutex;

use crate::adapters::Mailbox;
use crate::boot;
use crate::log::Logger;
use crate::probes::Probes;
use crate::warm::{Warm, warm};

/// What a check needs, as the daemon started: its folder, its environment, its log, and the
/// versions printed so far.
#[derive(Debug)]
pub struct Catalog {
    home: PathBuf,
    env: BTreeMap<String, String>,
    log: Logger,
    /// Taken by the one check running (the core starts one at a time), never held across
    /// another lock.
    probes: Mutex<Probes>,
}

impl Catalog {
    /// The catalog of the daemon whose folder is `home`, with the versions its boot printed.
    #[must_use]
    pub fn new(
        home: PathBuf,
        env: BTreeMap<String, String>,
        log: Logger,
        probes: Probes,
    ) -> Arc<Self> {
        Arc::new(Self {
            home,
            env,
            log,
            probes: Mutex::new(probes),
        })
    }

    /// The daemon's folder.
    #[must_use]
    pub fn home(&self) -> &std::path::Path {
        &self.home
    }

    /// The environment the daemon was started with.
    #[must_use]
    pub const fn env(&self) -> &BTreeMap<String, String> {
        &self.env
    }
}

/// Every harness checked now, as the core keeps them; or why the check could not be made. The
/// warm-up runs first and reports its steps to `mailbox`; with `network` (a client's refresh)
/// the registry is fetched again whatever its age.
///
/// # Errors
/// Why not, in words: no catalog given yet, or a source that no longer reads.
pub async fn check(
    catalog: Option<Arc<Catalog>>,
    network: bool,
    mailbox: &Mailbox,
) -> Result<Vec<HarnessEntry>, String> {
    let Some(catalog) = catalog else {
        return Err("the daemon's harnesses are not set up".to_owned());
    };
    let mut probes = catalog.probes.lock().await;
    let given = Warm {
        home: &catalog.home,
        env: &catalog.env,
        log: catalog.log,
        mailbox: Some(mailbox),
    };
    warm(given, network, &mut probes).await;
    let found = boot::harnesses_with(&catalog.home, &catalog.env, &mut probes)
        .await
        .map_err(|error| error.to_string())?;
    Ok(found.resolved.iter().map(boot::entry).collect())
}
