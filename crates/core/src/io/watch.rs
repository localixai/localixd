//! Watches the core opens, and what they report: the session index's outside changes. The shell
//! opens a machine watch of the folder (`localixd-fs`), folds its events into the names changed
//! (`localixd-files`'s `Watches::watch_names`, its quiet and its reopening after a failure are due
//! moments there), and hands the core each burst as one [`WatchEvent::Names`].

use localixd_contracts::ext::files::FilesChanged;
use localixd_contracts::ids::HarnessId;

/// A watch the core asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchCall {
    /// Follow the names of the files changed under `root`, the folder `harness` keeps its
    /// sessions in, for as long as the daemon runs; asked once per harness.
    Follow {
        /// The harness.
        harness: HarnessId,
        /// Its sessions folder (`sessionsAt`), as boot resolved it.
        root: String,
    },
    /// Follow the files under `root` (a real path) for `_ai.localix/files/watch`, and the git
    /// folder of a repository the root is inside of: asked once per root however many connections
    /// follow it, until [`WatchCall::UnfollowFiles`].
    FollowFiles {
        /// The folder.
        root: String,
    },
    /// Stop following `root`'s files: its last follower left.
    UnfollowFiles {
        /// The folder.
        root: String,
    },
    /// Follow the folder a harness's command is installed in: any change there is told as
    /// [`WatchEvent::Install`], until [`WatchCall::UnfollowInstall`].
    FollowInstall {
        /// The folder, as the command's path names it.
        place: String,
    },
    /// Stop following an install folder: no harness found lives there, or no client listens.
    UnfollowInstall {
        /// The folder.
        place: String,
    },
}

/// What a watch reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    /// Files changed under the folder `harness` keeps its sessions in.
    Names {
        /// The harness.
        harness: HarnessId,
        /// The names changed, relative to the folder, each once; `None`: something changed and
        /// the machine cannot say what (a dropped event, a watch that failed): read it all.
        names: Option<Vec<String>>,
    },
    /// The files under a followed root changed, folded and settled (`localixd-files`'s
    /// `Watches`): the folders, whether the repository changed (`{ dirs: [], git: true }` for one
    /// whose git folder is above the root), or `dropped` when the root was let go to make room
    /// (it is followed no more, and needs no [`WatchCall::UnfollowFiles`]).
    Files(FilesChanged),
    /// Something changed in an install folder followed ([`WatchCall::FollowInstall`]).
    Install {
        /// The folder, as it was followed.
        place: String,
    },
}
