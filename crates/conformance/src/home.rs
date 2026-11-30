//! A daemon's own folder for one run (`LOCALIXD_HOME`), made fresh and removed after
//! (test-fixture-raii), with one harness: the test kit's scripted fake agent (`fake-agent`), and
//! the registry kept, fresh and empty, as on a machine set up already: the daemon fetches no
//! registry and installs no adapter, so nothing of the machine's or the network's enters a run.
//! Its `daemon.toml` turns off learning the harnesses before any session (`[harnesses] learn`):
//! a harness started at the daemon's start, beside a case's own calls, would make a run's
//! messages depend on which came first.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static MADE: AtomicU64 = AtomicU64::new(0);

/// What every run's `daemon.toml` says besides a case's own tables.
const SETTLED: &str = "[harnesses]\nlearn = false\n";

/// A fresh daemon folder, a folder outside it for sessions to work in (the daemon refuses a
/// session in its own folder), and an empty folder first on the daemon's PATH (where a case
/// puts a command the daemon is to find), all removed when dropped.
#[derive(Debug)]
pub struct Home {
    path: PathBuf,
    work: PathBuf,
    bin: PathBuf,
}

impl Home {
    /// Makes the folder (0700, as the daemon wants it) and its `harnesses.toml`.
    ///
    /// # Panics
    /// When the system's temporary folder cannot be written: the run cannot start.
    #[must_use]
    pub fn new() -> Self {
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        // The system's temporary folder by its real path (on macOS `/var` is a link to
        // `/private/var`): the daemon answers a folder by its real path (S2), so a client that
        // names it otherwise would put two spellings of one folder in the trace.
        let temp = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let path = temp.join(format!(
            "localixd-conformance-{}-{made}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let fake = serde_json::Value::from(crate::fake_agent().display().to_string());
        let harnesses = format!(
            "default = \"fake\"\n\n\
             [[harness]]\nid = \"fake\"\nname = \"Fake\"\nargv = [{fake}]\n"
        );
        std::fs::write(path.join("harnesses.toml"), harnesses).unwrap();
        std::fs::write(path.join("daemon.toml"), SETTLED).unwrap();
        let registry = r#"{"url":"https://r.example/registry.json","fetchedAt":"2026-11-28T00:00:00.000Z","entries":[],"icons":{}}"#;
        std::fs::write(path.join("registry.cache.json"), registry).unwrap();
        let mut work = path.clone().into_os_string();
        work.push("-work");
        let work = PathBuf::from(work);
        std::fs::create_dir_all(&work).unwrap();
        let mut bin = path.clone().into_os_string();
        bin.push("-bin");
        let bin = PathBuf::from(bin);
        std::fs::create_dir_all(&bin).unwrap();
        Self { path, work, bin }
    }

    /// The folder first on the daemon's PATH, empty unless a case puts a command there.
    #[must_use]
    pub fn bin(&self) -> &Path {
        &self.bin
    }

    /// The folder sessions work in.
    #[must_use]
    pub fn work(&self) -> &Path {
        &self.work
    }

    /// The folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes `daemon.toml` as `tables` and the run's own `[harnesses]`.
    ///
    /// # Errors
    /// The file could not be written.
    pub fn settings(&self, tables: &str) -> std::io::Result<()> {
        std::fs::write(
            self.path.join("daemon.toml"),
            format!("{tables}\n{SETTLED}"),
        )
    }
}

impl Default for Home {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // A folder that cannot be removed is left in the temporary folder; the run's verdict
        // stands.
        for folder in [&self.path, &self.work, &self.bin] {
            if let Err(error) = std::fs::remove_dir_all(folder) {
                eprintln!("conformance: {} left behind: {error}", folder.display());
            }
        }
    }
}
