//! Every `_ai.localix/*` method, one list: each is a marker type whose [`Call`] names its params
//! and its result, a member of the closed [`Method`], and a variant of [`Request`], the call as the
//! daemon parses it. A method added to the list has all three, and `tests/schema.rs` fails until
//! the exported schema names it with the same shapes.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::access::{AccessAskParams, AccessAskResult};
use crate::ext::Bare;
use crate::ext::devices::{
    DevicesInviteParams, DevicesInviteResult, DevicesListResult, DevicesRevokeParams,
};
use crate::ext::files::{
    AtEntry, FilesDeleteParams, FilesListParams, FilesListResult, FilesReadResult,
    FilesRenameParams, FilesSearchParams, FilesSearchResult, FilesWriteParams, FilesWriteResult,
    InRoot,
};
use crate::ext::git::{
    GitBranchesResult, GitCheckoutParams, GitCommitParams, GitCommitResult, GitDiffParams,
    GitDiffResult, GitLogParams, GitLogResult, GitPathsParams, GitStatusResult,
};
use crate::ext::harnesses::{HarnessesListResult, HarnessesRefreshResult};
use crate::ext::machine::MachineInfoResult;
use crate::ext::manage::{
    HarnessesAddParams, HarnessesAddResult, HarnessesAvailableResult, HarnessesRemoveParams,
    HarnessesRemoveResult,
};
use crate::ext::sessions::{
    SessionHistoryParams, SessionHistoryResult, SessionRenameParams, SessionsSinceParams,
    SessionsSinceResult,
};
use crate::ext::usage::UsageListResult;

/// A value of the wire: what every params, result and notification type is.
pub trait Shape:
    Serialize + DeserializeOwned + Clone + PartialEq + std::fmt::Debug + 'static
{
}

impl<T: Serialize + DeserializeOwned + Clone + PartialEq + std::fmt::Debug + 'static> Shape for T {}

/// One method of ours: its name on the wire, what it is given and what it answers.
pub trait Call {
    /// The method's name, `_ai.localix/...`.
    const NAME: &'static str;
    /// What it is given.
    type Params: Shape;
    /// What it answers.
    type Result: Shape;
}

/// Why a call of ours did not parse.
#[derive(Debug, thiserror::Error)]
pub enum RequestError {
    /// No method of ours has the name.
    #[error("no method of ours is named {0:?}")]
    Unknown(String),
    /// The params are not what the method takes (`-32602`).
    #[error("the params of {method} are not what it takes")]
    Params {
        /// The method.
        method: &'static str,
        /// What was wrong.
        #[source]
        source: serde_json::Error,
    },
}

macro_rules! methods {
    ($($(#[$doc:meta])* $marker:ident = $name:literal: $params:ty => $result:ty;)*) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
            pub struct $marker;

            impl Call for $marker {
                const NAME: &'static str = $name;
                type Params = $params;
                type Result = $result;
            }
        )*

        /// Every method of ours a client calls on the daemon, in the contract's order.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Method {
            $($(#[$doc])* $marker,)*
        }

        impl Method {
            /// Every method, in the contract's order.
            pub const ALL: &'static [Self] = &[$(Self::$marker),*];

            /// The method's name on the wire.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$marker => $name,)*
                }
            }

            /// The method of ours with this name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$marker),)*
                    _ => None,
                }
            }
        }

        /// A call of ours, its params parsed.
        #[derive(Debug, Clone, PartialEq)]
        pub enum Request {
            $($(#[$doc])* $marker($params),)*
        }

        impl Request {
            /// The call of `method` with `params` (JSON text): no params, or `null`, is `{}`.
            ///
            /// # Errors
            /// [`RequestError::Unknown`] for a name no method of ours has, and
            /// [`RequestError::Params`] for params the method does not take.
            pub fn parse(method: &str, params: Option<&str>) -> Result<Self, RequestError> {
                let method = Method::from_name(method)
                    .ok_or_else(|| RequestError::Unknown(method.to_owned()))?;
                let params = params.filter(|text| text.trim() != "null").unwrap_or("{}");
                let refused = |source| RequestError::Params { method: method.name(), source };
                match method {
                    $(Method::$marker => serde_json::from_str(params).map(Self::$marker),)*
                }
                .map_err(refused)
            }

            /// The params as JSON text, as a client writes the call.
            ///
            /// # Errors
            /// What `serde_json` fails with writing them (it does not, for these types).
            pub fn params_text(&self) -> Result<String, serde_json::Error> {
                match self {
                    $(Self::$marker(params) => serde_json::to_string(params),)*
                }
            }

            /// Which method it calls.
            #[must_use]
            pub const fn method(&self) -> Method {
                match self {
                    $(Self::$marker(_) => Method::$marker,)*
                }
            }
        }

        /// Visits every method, in the contract's order.
        pub(crate) fn each_method(visit: &mut impl crate::ext::contract::Visit) {
            $(visit.method::<$marker>();)*
        }
    };
}

methods! {
    /// Every harness the daemon knows, as it last checked them on this machine.
    HarnessesList = "_ai.localix/harnesses/list": Bare => HarnessesListResult;
    /// Checks every harness again now, answering the new list with the ids that changed.
    HarnessesRefresh = "_ai.localix/harnesses/refresh": Bare => HarnessesRefreshResult;
    /// Every agent the ACP registry lists, and how each would be installed here.
    HarnessesAvailable = "_ai.localix/harnesses/available": Bare => HarnessesAvailableResult;
    /// Adds one of the registry's agents, then checks every harness again.
    HarnessesAdd = "_ai.localix/harnesses/add": HarnessesAddParams => HarnessesAddResult;
    /// Takes an added agent away, then checks every harness again.
    HarnessesRemove = "_ai.localix/harnesses/remove": HarnessesRemoveParams => HarnessesRemoveResult;
    /// The entries of one folder inside a root, folders first, each by name.
    FilesList = "_ai.localix/files/list": FilesListParams => FilesListResult;
    /// One file: its text when it is text and small enough, and always its size and hash.
    FilesRead = "_ai.localix/files/read": AtEntry => FilesReadResult;
    /// Writes a file whole, atomically, over the version `base` names.
    FilesWrite = "_ai.localix/files/write": FilesWriteParams => FilesWriteResult;
    /// Makes a folder, and the folders above it that are missing.
    FilesMkdir = "_ai.localix/files/mkdir": AtEntry => Bare;
    /// Renames or moves an entry inside the root, never over something that exists.
    FilesRename = "_ai.localix/files/rename": FilesRenameParams => Bare;
    /// Deletes an entry for good; a folder with anything in it needs `recursive`.
    FilesDelete = "_ai.localix/files/delete": FilesDeleteParams => Bare;
    /// Files and folders whose names match a query, best first.
    FilesSearch = "_ai.localix/files/search": FilesSearchParams => FilesSearchResult;
    /// Sends this connection `_ai.localix/files/changed` for the root.
    FilesWatch = "_ai.localix/files/watch": InRoot => Bare;
    /// Stops the changes of a root reaching this connection.
    FilesUnwatch = "_ai.localix/files/unwatch": InRoot => Bare;
    /// The folder's repository: branch, upstream distance and every changed file.
    GitStatus = "_ai.localix/git/status": InRoot => GitStatusResult;
    /// One file's unified diff.
    GitDiff = "_ai.localix/git/diff": GitDiffParams => GitDiffResult;
    /// The local branches, the one checked out, and how far each is from its upstream.
    GitBranches = "_ai.localix/git/branches": InRoot => GitBranchesResult;
    /// A page of the commits reachable from the head, newest first.
    GitLog = "_ai.localix/git/log": GitLogParams => GitLogResult;
    /// Puts the paths as they are in the work tree into the index.
    GitStage = "_ai.localix/git/stage": GitPathsParams => Bare;
    /// Takes the paths out of the index back to the head.
    GitUnstage = "_ai.localix/git/unstage": GitPathsParams => Bare;
    /// Commits what is staged with the person's own git identity and hooks.
    GitCommit = "_ai.localix/git/commit": GitCommitParams => GitCommitResult;
    /// Switches to an existing local branch.
    GitCheckout = "_ai.localix/git/checkout": GitCheckoutParams => Bare;
    /// Throws away the work tree changes of the paths.
    GitDiscard = "_ai.localix/git/discard": GitPathsParams => Bare;
    /// Each harness's usage as it last said it.
    UsageList = "_ai.localix/usage/list": Bare => UsageListResult;
    /// Each harness's usage as the board holds it now: nothing is read, a harness tells its own.
    UsageRefresh = "_ai.localix/usage/refresh": Bare => UsageListResult;
    /// Sends this connection `_ai.localix/usage/changed`.
    UsageWatch = "_ai.localix/usage/watch": Bare => Bare;
    /// Stops `_ai.localix/usage/changed` reaching this connection.
    UsageUnwatch = "_ai.localix/usage/unwatch": Bare => Bare;
    /// The machine's system, processor, name and memory, and the daemon's version and uptime.
    MachineInfo = "_ai.localix/machine/info": Bare => MachineInfoResult;
    /// Gives a session the person's title.
    SessionRename = "_ai.localix/session/rename": SessionRenameParams => Bare;
    /// A page of the history the daemon keeps of a session, older than a mark.
    SessionHistory = "_ai.localix/session/history": SessionHistoryParams => SessionHistoryResult;
    /// The changes to the session list after a cursor.
    SessionsSince = "_ai.localix/sessions/since": SessionsSinceParams => SessionsSinceResult;
    /// Holds a one-time invite for one more browser.
    DevicesInvite = "_ai.localix/devices/invite": DevicesInviteParams => DevicesInviteResult;
    /// This machine's devices and the profiles an invite may name.
    DevicesList = "_ai.localix/devices/list": Bare => DevicesListResult;
    /// Revokes a device: its tokens or key and its grant go, and its live connections close.
    DevicesRevoke = "_ai.localix/devices/revoke": DevicesRevokeParams => Bare;
}

/// `_ai.localix/access/ask`, the one method the daemon calls on a client (one that manages
/// devices): whether another device may do what its grant says to ask about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AccessAsk;

impl Call for AccessAsk {
    const NAME: &'static str = "_ai.localix/access/ask";
    type Params = AccessAskParams;
    type Result = AccessAskResult;
}
