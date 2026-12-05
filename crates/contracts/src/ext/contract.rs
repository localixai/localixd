//! The whole contract as one walk, in the order and with the names of the exported schema: every
//! method both ways, every notification, every `_meta` key with its shape, the shapes named on
//! their own, and the `data` of our error codes. A checker visits it with its own [`Visit`] (the
//! schema test does), so nothing is listed twice.

use crate::access::{ACCESS_REFUSED, AccessRefusal, DeviceGrant};
use crate::ext::git::{GIT_REFUSED, GitRefusal};
use crate::ext::harnesses::{HarnessDetail, HarnessSummary};
use crate::ext::manage::RegistryAgent;
use crate::ext::methods::{AccessAsk, Call, Shape, each_method};
use crate::ext::notifications::{Notify, each_notification};
use crate::ext::sessions::SessionEntry;
use crate::ext::sign_in::{HarnessAuthMethod, TerminalSignIn, TerminalVariable};
use crate::ext::usage::HarnessUsage;
use crate::meta::{
    ApprovalsMeta, AtMeta, DaemonMeta, HarnessMeta, HarnessPick, ListMeta, MetaKey, PlaceMeta,
    PromptMeta, ProtocolMeta, StateMeta, SubagentMeta, TerminalsMeta, TurnMeta,
};
use crate::stream::{Cursor, HistoryMeta};

/// What a walk of the contract is shown, one call per piece.
pub trait Visit {
    /// A method a client calls on the daemon.
    fn method<M: Call>(&mut self);
    /// A method the daemon calls on a client.
    fn client_method<M: Call>(&mut self);
    /// A notification the daemon sends.
    fn notification<N: Notify>(&mut self);
    /// The shape `T`, named `def`, under the `_meta` key `key`.
    fn meta<T: Shape>(&mut self, key: MetaKey, def: &'static str);
    /// A shape named on its own, `def`, that others refer to.
    fn shape<T: Shape>(&mut self, def: &'static str);
    /// The `data` of the error code `code`, named `def`.
    fn error<T: Shape>(&mut self, code: i32, def: &'static str);
}

/// Shows `visit` the whole contract.
pub fn visit(visit: &mut impl Visit) {
    visit.shape::<HarnessSummary>("HarnessSummary");
    visit.shape::<HarnessDetail>("HarnessDetail");
    visit.shape::<HarnessAuthMethod>("HarnessAuthMethod");
    visit.shape::<TerminalSignIn>("TerminalSignIn");
    visit.shape::<TerminalVariable>("TerminalVariable");
    visit.shape::<RegistryAgent>("RegistryAgent");
    visit.shape::<DeviceGrant>("DeviceGrant");
    visit.shape::<AccessRefusal>("AccessRefusal");
    visit.shape::<GitRefusal>("GitRefusal");
    visit.shape::<HarnessUsage>("HarnessUsage");
    visit.shape::<SessionEntry>("SessionEntry");
    each_method(visit);
    visit.client_method::<AccessAsk>();
    each_notification(visit);
    visit.meta::<DaemonMeta>(MetaKey::Daemon, "DaemonMeta");
    visit.meta::<ProtocolMeta>(MetaKey::Protocol, "ProtocolMeta");
    visit.meta::<HarnessMeta>(MetaKey::Harness, "HarnessMeta");
    visit.meta::<HarnessPick>(MetaKey::Harness, "HarnessPick");
    // The harness a sign-in call is for, and the one an `auth/status_update` came from.
    visit.meta::<HarnessPick>(MetaKey::Harness, "HarnessPick");
    visit.meta::<HarnessPick>(MetaKey::Harness, "HarnessPick");
    visit.meta::<SubagentMeta>(MetaKey::Subagent, "SubagentMeta");
    visit.meta::<Cursor>(MetaKey::Cursor, "Cursor");
    visit.meta::<AtMeta>(MetaKey::At, "At");
    visit.meta::<TurnMeta>(MetaKey::Turn, "TurnMeta");
    visit.meta::<ListMeta>(MetaKey::List, "ListMeta");
    visit.meta::<PromptMeta>(MetaKey::Prompt, "PromptMeta");
    visit.meta::<PlaceMeta>(MetaKey::Place, "PlaceMeta");
    visit.meta::<HistoryMeta>(MetaKey::History, "HistoryMeta");
    visit.meta::<ApprovalsMeta>(MetaKey::Approvals, "ApprovalsMeta");
    visit.meta::<TerminalsMeta>(MetaKey::Terminals, "TerminalsMeta");
    visit.meta::<StateMeta>(MetaKey::State, "StateMeta");
    visit.error::<AccessRefusal>(ACCESS_REFUSED, "AccessRefusal");
    visit.error::<GitRefusal>(GIT_REFUSED, "GitRefusal");
}
