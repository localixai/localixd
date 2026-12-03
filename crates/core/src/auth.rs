//! A harness signed in through the daemon: ACP's sign-in calls (`auth/login`, `auth/logout`,
//! `auth/status`, `providers/list`, `providers/set`, `providers/disable`) passed through to the
//! harness a client names in `_meta["ai.localix/harness"]` (else the default), started for it when
//! it is not running, and its answer passed back; what a harness says of its sign-in unasked
//! (`auth/status_update`) is told to every client whose device may sign it in, with the harness's
//! id in `_meta`. The gate holds each call to `agents.login` on that harness (S1); the daemon reads
//! no credential and keeps nothing of what crosses (S8, D5): the `_meta` cut is the boundary's
//! (D4), and a harness is named by its id alone (D1).

use localixd_contracts::access::{AskTarget, Capability, Decision};
use localixd_contracts::acp::{
    AuthStatusRequest, AuthStatusUpdateNotification, DisableProviderRequest, Error,
    ListProvidersRequest, LoginAuthRequest, LogoutAuthRequest, SetProviderRequest,
};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::meta::HARNESS;
use localixd_contracts::wire::Meta;
use serde_json::{Value, json};

use crate::access::boundary::asked_harness;
use crate::access::touches::{Touched, Touches};
use crate::access::{Need, decision_for};
use crate::files::given;
use crate::machine::{self, Caller, HarnessCaller, Machine, Reply};
use crate::route::{Family, Parsed, params};
use crate::{ConnId, HarnessConn, World};

/// A client's sign-in call, read as ACP's.
#[derive(Debug, PartialEq)]
pub enum Call {
    /// `auth/login`.
    Login(LoginAuthRequest),
    /// `auth/logout`.
    Logout(LogoutAuthRequest),
    /// `auth/status`.
    Status(AuthStatusRequest),
    /// `providers/list`.
    ProvidersList(ListProvidersRequest),
    /// `providers/set`.
    ProvidersSet(SetProviderRequest),
    /// `providers/disable`.
    ProvidersDisable(DisableProviderRequest),
}

impl Call {
    /// What the call carries in `_meta`: the harness it is for.
    const fn meta(&self) -> Option<&Meta> {
        match self {
            Self::Login(call) => call.meta.as_ref(),
            Self::Logout(call) => call.meta.as_ref(),
            Self::Status(call) => call.meta.as_ref(),
            Self::ProvidersList(call) => call.meta.as_ref(),
            Self::ProvidersSet(call) => call.meta.as_ref(),
            Self::ProvidersDisable(call) => call.meta.as_ref(),
        }
    }

    /// The call as the harness is sent it.
    fn params(&self) -> Result<Value, serde_json::Error> {
        match self {
            Self::Login(call) => serde_json::to_value(call),
            Self::Logout(call) => serde_json::to_value(call),
            Self::Status(call) => serde_json::to_value(call),
            Self::ProvidersList(call) => serde_json::to_value(call),
            Self::ProvidersSet(call) => serde_json::to_value(call),
            Self::ProvidersDisable(call) => serde_json::to_value(call),
        }
    }
}

impl Family for Call {
    fn parse(method: &str, given: Value) -> Parsed<Self> {
        let given = self::given(given);
        Parsed::Mine(match method {
            "auth/login" => params(given).map(Self::Login),
            "auth/logout" => params(given).map(Self::Logout),
            "auth/status" => params(given).map(Self::Status),
            "providers/list" => params(given).map(Self::ProvidersList),
            "providers/set" => params(given).map(Self::ProvidersSet),
            "providers/disable" => params(given).map(Self::ProvidersDisable),
            _ => return Parsed::Other(given),
        })
    }

    fn method(&self) -> &'static str {
        match self {
            Self::Login(_) => "auth/login",
            Self::Logout(_) => "auth/logout",
            Self::Status(_) => "auth/status",
            Self::ProvidersList(_) => "providers/list",
            Self::ProvidersSet(_) => "providers/set",
            Self::ProvidersDisable(_) => "providers/disable",
        }
    }
}

/// Each names the harness its `_meta` asks for (else the default): the gate holds it to
/// `agents.login` there.
impl Touches for Call {
    fn touches(&self) -> Touched<'_> {
        Touched::harness(self.meta())
    }
}

/// A harness's notification about its sign-in.
#[derive(Debug, PartialEq)]
pub enum HarnessNote {
    /// `auth/status_update`.
    StatusUpdate(AuthStatusUpdateNotification),
}

impl Family for HarnessNote {
    fn parse(method: &str, given: Value) -> Parsed<Self> {
        match method {
            "auth/status_update" => Parsed::Mine(params(given).map(Self::StatusUpdate)),
            _ => Parsed::Other(given),
        }
    }

    fn method(&self) -> &'static str {
        match self {
            Self::StatusUpdate(_) => "auth/status_update",
        }
    }
}

/// What the family waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// The harness's answer to a client's call.
    Forward(Caller),
}

/// The sign-in family: it keeps nothing of its own.
#[derive(Debug, Default)]
pub struct Auth;

impl Machine for Auth {
    type Call = Call;
    type Note = machine::Unfilled;
    type Waiting = Waiting;
    type Due = machine::Unfilled;
    type HarnessCall = machine::Unfilled;
    type HarnessNote = HarnessNote;

    fn call(&mut self, world: &mut World, from: Caller, call: Call) {
        let asked = asked_harness(call.meta());
        let harness = match asked {
            Some(asked) => HarnessId::try_from(asked.to_owned()).ok(),
            None => world.pool().default_harness().cloned(),
        };
        let Some(harness) = harness else {
            let error = Error::invalid_params().data("no harness named, and none is the default");
            return world.answer(from.conn, from.req, Err(error));
        };
        let sent = call
            .params()
            .map_err(|error| Error::internal_error().data(error.to_string()))
            .and_then(|params| {
                let waiting = machine::Waiting::Auth(Waiting::Forward(from));
                world.ask_harness(&harness, call.method(), params, waiting)
            });
        if let Err(error) = sent {
            world.answer(from.conn, from.req, Err(error));
        }
    }

    fn note(&mut self, _world: &mut World, _conn: ConnId, _note: machine::Unfilled) {}

    fn harness_call(&mut self, _world: &mut World, _from: HarnessCaller, _: machine::Unfilled) {}

    fn harness_note(&mut self, world: &mut World, conn: HarnessConn, note: HarnessNote) {
        let HarnessNote::StatusUpdate(update) = note;
        let Some(harness) = world.pool().harness_of(conn).cloned() else {
            return;
        };
        let Ok(mut params) = world.serialized(&update) else {
            return;
        };
        if let Value::Object(object) = &mut params {
            let meta = object.entry("_meta").or_insert_with(|| json!({}));
            if let Value::Object(meta) = meta {
                meta.insert(HARNESS.to_owned(), json!({ "id": harness.as_str() }));
            }
        }
        for conn in signers(world, &harness) {
            world.notify(conn, "auth/status_update", params.clone());
        }
    }

    fn answered(&mut self, world: &mut World, waiting: Waiting, reply: Reply) {
        let Waiting::Forward(from) = waiting;
        let answer = match reply {
            Reply::Rpc(result) => result,
            Reply::Read(_) | Reply::Store(_) | Reply::Git(_) => {
                Err(Error::internal_error().data("not the harness's answer"))
            }
        };
        world.answer(from.conn, from.req, answer);
    }

    fn due(&mut self, _world: &mut World, _due: machine::Unfilled) {}

    fn event(&mut self, _world: &mut World, _event: &machine::Event) {}

    fn closed(&mut self, _world: &mut World, _conn: ConnId) {}
}

/// The clients that said `initialize` whose device may sign `harness` in (S1).
fn signers(world: &World, harness: &HarnessId) -> Vec<ConnId> {
    let need = Need {
        capability: Capability::AgentsLogin,
        target: AskTarget {
            folder: None,
            harness: Some(harness.clone()),
        },
    };
    (world.peers().iter())
        .filter(|(_, peer)| peer.initialized())
        .filter(|(_, peer)| decision_for(peer.grant(), &need, false) != Decision::Deny)
        .map(|(conn, _)| conn)
        .collect()
}

#[cfg(test)]
mod tests;
