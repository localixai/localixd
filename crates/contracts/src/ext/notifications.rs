//! What the daemon sends a client that watches: each a marker whose [`Notify`] names its params.

use crate::access::AccessChanged;
use crate::ext::files::FilesChanged;
use crate::ext::harnesses::{HarnessesChanged, HarnessesPreparing};
use crate::ext::methods::Shape;
use crate::ext::sessions::{SessionState, SessionTerminal, SessionsChanged, SessionsPending};
use crate::ext::usage::UsageChanged;
use crate::stream::SessionGap;

/// One notification of ours: its name on the wire and what it carries.
pub trait Notify {
    /// The notification's name, `_ai.localix/...`.
    const NAME: &'static str;
    /// What it carries.
    type Params: Shape;
}

macro_rules! notifications {
    ($($(#[$doc:meta])* $marker:ident = $name:literal: $params:ty;)*) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
            pub struct $marker;

            impl Notify for $marker {
                const NAME: &'static str = $name;
                type Params = $params;
            }
        )*

        /// Visits every notification, in the contract's order.
        pub(crate) fn each_notification(visit: &mut impl crate::ext::contract::Visit) {
            $(visit.notification::<$marker>();)*
        }
    };
}

notifications! {
    /// This connection's device was granted something else: the whole new grant.
    AccessChangedNote = "_ai.localix/access/changed": AccessChanged;
    /// Folders under a watched root changed.
    FilesChangedNote = "_ai.localix/files/changed": FilesChanged;
    /// A harness was installed, upgraded, removed or found missing.
    HarnessesChangedNote = "_ai.localix/harnesses/changed": HarnessesChanged;
    /// The daemon makes harnesses ready on its own: every step and where it stands.
    HarnessesPreparingNote = "_ai.localix/harnesses/preparing": HarnessesPreparing;
    /// A watcher did not get every update of a session after its cursor.
    SessionGapNote = "_ai.localix/session/gap": SessionGap;
    /// What runs in a session, for a v1 client that advertised `ai.localix/state`.
    SessionStateNote = "_ai.localix/session/state": SessionState;
    /// A command's output, for a v1 client that advertised `ai.localix/terminals`.
    SessionTerminalNote = "_ai.localix/session/terminal": SessionTerminal;
    /// A session this client could list was created, updated or deleted.
    SessionsChangedNote = "_ai.localix/sessions/changed": SessionsChanged;
    /// A harness's sessions were read for the first time.
    SessionsPendingNote = "_ai.localix/sessions/pending": SessionsPending;
    /// A harness's usage reads differently now.
    UsageChangedNote = "_ai.localix/usage/changed": UsageChanged;
}
