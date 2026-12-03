//! What a call touches, for the gate: the session it names, the folder it opens or works on, the
//! harness it picks, the MCP servers it names, the model it would move a session to. Each family
//! says it of its own calls ([`Touches`], beside its `Call`, matched without a wildcard: `Touches
//! for route::Call` asks it of every family, so a new variant does not compile until it says what
//! it touches); the gate reads nothing else of a call, and reads it before the family runs.

use std::path::Path;

use localixd_contracts::acp::{
    InitialSessionConfigOption, McpServer, NewSessionRequest, SessionConfigOptionValue,
    SessionOptionsRequest,
};
use localixd_contracts::wire::Meta;

use crate::machine;
use crate::route::Call;

/// The config option of the daemon's model picker, whose values name a harness (`PICKER_ID`).
pub const PICKER_ID: &str = "model";

/// What one call touches, borrowed from its params.
#[derive(Debug, Clone, Copy, Default)]
pub struct Touched<'a> {
    pub(super) session: Option<&'a str>,
    pub(super) cwd: Option<&'a Path>,
    pub(super) root: Option<&'a str>,
    pub(super) meta: Option<&'a Meta>,
    pub(super) servers: &'a [McpServer],
    pub(super) option: Option<(&'a str, &'a SessionConfigOptionValue)>,
    pub(super) initial: &'a [InitialSessionConfigOption],
}

impl<'a> Touched<'a> {
    /// A call that names nothing the gate reads.
    pub const NOTHING: Self = Self {
        session: None,
        cwd: None,
        root: None,
        meta: None,
        servers: &[],
        option: None,
        initial: &[],
    };

    /// A call on one session (`sessionId`).
    #[must_use]
    pub fn session(id: &'a str) -> Self {
        Self {
            session: Some(id),
            ..Self::NOTHING
        }
    }

    /// `session/new`: its folder, the harness its `_meta` picks, its MCP servers and initial
    /// options.
    #[must_use]
    pub fn new_session(request: &'a NewSessionRequest) -> Self {
        Self {
            cwd: Some(request.cwd.as_ref()),
            meta: request.meta.as_ref(),
            servers: &request.mcp_servers,
            initial: &request.config_options,
            ..Self::NOTHING
        }
    }

    /// `session/options`: the folder and the harness its `_meta` picks, as a new session there
    /// would touch them (it may start the harness to learn its options), and the session, when
    /// it asks of one.
    #[must_use]
    pub fn options(request: &'a SessionOptionsRequest) -> Self {
        Self {
            session: request.session_id.as_ref().map(|id| &*id.0),
            cwd: Some(request.cwd.as_ref()),
            meta: request.meta.as_ref(),
            ..Self::NOTHING
        }
    }

    /// Opening a session that exists (`session/resume`): it, the folder it is opened in, and the
    /// MCP servers it is opened with.
    #[must_use]
    pub fn open(id: &'a str, cwd: Option<&'a Path>, servers: &'a [McpServer]) -> Self {
        Self {
            session: Some(id),
            cwd,
            servers,
            ..Self::NOTHING
        }
    }

    /// `session/set_config_option`: the session and the option's new value.
    #[must_use]
    pub fn option(id: &'a str, config: &'a str, value: &'a SessionConfigOptionValue) -> Self {
        Self {
            session: Some(id),
            option: Some((config, value)),
            ..Self::NOTHING
        }
    }

    /// A call passed through to the harness its `_meta` asks for (else the default).
    #[must_use]
    pub const fn harness(meta: Option<&'a Meta>) -> Self {
        Self {
            meta,
            ..Self::NOTHING
        }
    }

    /// A call on a folder's files (`root`).
    #[must_use]
    pub fn root(root: &'a str) -> Self {
        Self {
            root: Some(root),
            ..Self::NOTHING
        }
    }
}

/// The harness a value of the model picker names (`parseModelValue`: `<harness>/<model>` or a
/// harness alone); none for any other option or value.
#[must_use]
pub fn picked_harness<'a>(config: &str, value: &'a SessionConfigOptionValue) -> Option<&'a str> {
    if config != PICKER_ID {
        return None;
    }
    let SessionConfigOptionValue::Id { value } = value else {
        return None;
    };
    let text: &str = &value.0;
    match text.split_once('/') {
        None => (!text.is_empty()).then_some(text),
        Some((harness, model)) => (!harness.is_empty() && !model.is_empty()).then_some(harness),
    }
}

/// What a family's call touches.
pub trait Touches {
    /// The parts of the call the gate reads.
    fn touches(&self) -> Touched<'_>;
}

impl Touches for Call {
    fn touches(&self) -> Touched<'_> {
        match self {
            Self::Protocol(call) => call.touches(),
            Self::Sessions(call) => call.touches(),
            Self::Index(call) => call.touches(),
            Self::Access(call) => call.touches(),
            Self::Files(call) => call.touches(),
            Self::Git(call) => call.touches(),
            Self::Host(call) => call.touches(),
            Self::Usage(call) => call.touches(),
            Self::Auth(call) => call.touches(),
        }
    }
}

/// A slot not filled yet makes no call.
impl Touches for machine::Unfilled {
    fn touches(&self) -> Touched<'_> {
        Touched::NOTHING
    }
}
