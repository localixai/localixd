//! A daemon's folder for one run (`LOCALIXD_HOME`), made fresh and removed after
//! (test-fixture-raii), with one harness: the test kit's fake agent as `fake-agent bench`, its
//! store made up front; the built-in harnesses are hidden so the machine's own agents never enter
//! a run.

use crate::Failure;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static MADE: AtomicU64 = AtomicU64::new(0);

/// What the fake harness holds when the daemon starts it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Store {
    /// Sessions in the work folder.
    pub(crate) sessions: u32,
    /// How many of them replay a history.
    pub(crate) held: u32,
    /// The bytes of text each such history holds.
    pub(crate) history_bytes: u64,
}

impl Store {
    /// A harness with no sessions yet.
    pub(crate) const EMPTY: Self = Self {
        sessions: 0,
        held: 0,
        history_bytes: 0,
    };
}

/// A run's folders: the daemon's own (0700), the one sessions work in, and their parent.
#[derive(Debug)]
pub(crate) struct Home {
    root: PathBuf,
}

impl Home {
    /// Makes the folders and the daemon's `harnesses.toml`, whose one harness runs the fake agent
    /// at `harness` with `store`.
    pub(crate) fn new(harness: &Path, store: Store) -> Result<Self, Failure> {
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("localixd-compare-{}-{made}", std::process::id()));
        let home = Self { root };
        let io = |e: std::io::Error| Failure::io("the run's folder", &e);
        std::fs::create_dir_all(home.daemon()).map_err(io)?;
        std::fs::set_permissions(home.daemon(), std::fs::Permissions::from_mode(0o700))
            .map_err(io)?;
        std::fs::create_dir_all(home.work()).map_err(io)?;
        let argv = [
            harness.display().to_string(),
            "bench".to_owned(),
            home.work().display().to_string(),
            store.sessions.to_string(),
            store.held.to_string(),
            store.history_bytes.to_string(),
        ];
        let argv: Vec<String> = argv
            .iter()
            .map(|arg| serde_json::Value::from(arg.as_str()).to_string())
            .collect();
        let harnesses = format!(
            "default = \"fake\"\n\n\
             [[harness]]\nid = \"fake\"\nname = \"Fake\"\nargv = [{}]\n",
            argv.join(", ")
        );
        std::fs::write(home.daemon().join("harnesses.toml"), harnesses).map_err(io)?;
        Ok(home)
    }

    /// The parent of the run's folders, where the daemon's stderr is kept.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// The daemon's own folder.
    pub(crate) fn daemon(&self) -> PathBuf {
        self.root.join("home")
    }

    /// The folder sessions work in.
    pub(crate) fn work(&self) -> PathBuf {
        self.root.join("work")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // A folder that cannot be removed stays in the temporary folder; the figures stand.
        let _left = std::fs::remove_dir_all(&self.root);
    }
}
