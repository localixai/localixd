//! A core with no harness and a fake keeper of devices: a list it answers and changes, the
//! revokes and invites it was asked for, and whether it runs at all (`acp --embedded` runs none).
//! A revoke reads the grants again and tells the core before it answers, as the shell's keeper
//! does.

use std::collections::BTreeMap;

use localixd_contracts::access::{Capability, Decision, Decisions, DeviceGrant};
use localixd_contracts::acp::Error;
use localixd_contracts::ext::devices::{DeviceRow, DevicesInviteParams, DevicesListResult};
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient};
use localixd_contracts::ids::DeviceId;
use localixd_contracts::time::{Now, Timestamp};
use localixd_core::access::Settings;
use localixd_core::{
    Boot, ClientEvent, ConnId, Core, DevicesAnswer, DevicesAsk, Effect, Input, Log,
};
use serde_json::{Value, json};

/// What the keeper answers an invite with.
pub(crate) const UNTIL: &str = "2026-11-28T12:10:00.000Z";

/// The fake keeper.
pub(crate) struct Keeper {
    pub(crate) runs: bool,
    pub(crate) list: DevicesListResult,
    pub(crate) revoked: Vec<(String, String)>,
    pub(crate) invited: Vec<(DevicesInviteParams, String)>,
    /// Refuses every invite with these words, as one for a profile `access.toml` lacks.
    pub(crate) refuse_invites: Option<String>,
}

/// The core, the keeper, and what the core sent.
pub(crate) struct Daemon {
    core: Core,
    pub(crate) keeper: Keeper,
    next_conn: u64,
    next_req: u64,
    sent: Vec<Effect>,
    /// Every device the keeper's grants let in, with its grant.
    grants: Vec<DeviceGrant>,
}

pub(crate) fn id(text: &str) -> DeviceId {
    DeviceId::try_from(text.to_owned()).unwrap()
}

/// A row as the keeper lists it.
pub(crate) fn row(device: &str, name: &str, profile: &str) -> DeviceRow {
    serde_json::from_value(json!({ "id": device, "name": name, "profile": profile })).unwrap()
}

/// The keeper's list: `local`, one owner browser, a chat phone.
pub(crate) fn list() -> DevicesListResult {
    DevicesListResult {
        devices: vec![
            row("local", "This machine", "owner"),
            row("web-0a1b2c3d", "Chrome on Mac", "owner"),
            row("phone", "Phone", "chat"),
        ],
        profiles: ["owner", "full", "chat", "approver", "viewer"]
            .map(|name| serde_json::from_value(json!(name)).unwrap())
            .to_vec(),
        meta: None,
    }
}

/// The person at the machine, or another device with every capability.
pub(crate) fn owner(device: &str) -> DeviceGrant {
    DeviceGrant {
        device: id(device),
        ..DeviceGrant::owner()
    }
}

/// A device that may read sessions, and not manage devices.
pub(crate) fn chat(device: &str) -> DeviceGrant {
    DeviceGrant {
        device: id(device),
        name: device.to_owned(),
        decisions: Decisions::all(Decision::Deny).with(Capability::SessionsRead, Decision::Allow),
        folders: None,
        harnesses: None,
    }
}

impl Daemon {
    pub(crate) fn new(runs: bool) -> Self {
        let core = Core::new(Boot {
            version: "0.1.0".to_owned(),
            harnesses: Vec::new(),
            default_harness: None,
            harness_idle_ms: localixd_core::harnesses::IDLE_MS,
            seed: 1,
            wall_ms: 1_764_288_000_000,
            access: Settings::default(),
            facts: BTreeMap::new(),
            learn_in: None,
            limits: BTreeMap::new(),
            rules: BTreeMap::new(),
        });
        Self {
            core,
            keeper: Keeper {
                runs,
                list: list(),
                revoked: Vec::new(),
                invited: Vec::new(),
                refuse_invites: None,
            },
            next_conn: 0,
            next_req: 0,
            sent: Vec::new(),
            grants: Vec::new(),
        }
    }

    fn feed(&mut self, input: Input) {
        let effects: Vec<Effect> = self.core.on(Now::from_millis(1), input).collect();
        for effect in effects {
            if let Effect::Devices(ask, call) = effect {
                for input in self.keep(ask, call) {
                    self.feed(input);
                }
            } else {
                self.sent.push(effect);
            }
        }
    }

    /// What the keeper sends back for `call`, in order.
    fn keep(&mut self, ask: AskId, call: DevicesAsk) -> Vec<Input> {
        let answer = |answer| Input::Devices(ask, answer);
        if !self.keeper.runs {
            let why = "this daemon keeps no devices: run localixd serve".to_owned();
            return vec![answer(DevicesAnswer::Unavailable(why))];
        }
        match call {
            DevicesAsk::List => {
                vec![answer(DevicesAnswer::Listed(Box::new(
                    self.keeper.list.clone(),
                )))]
            }
            DevicesAsk::Invite { invite, by } => {
                if let Some(why) = self.keeper.refuse_invites.clone() {
                    return vec![answer(DevicesAnswer::Refused(why))];
                }
                self.keeper.invited.push((*invite, by.to_string()));
                let until = Timestamp::try_from(UNTIL.to_owned()).unwrap();
                vec![answer(DevicesAnswer::Invited(until))]
            }
            DevicesAsk::Revoke { device, by } => {
                self.keeper
                    .revoked
                    .push((device.to_string(), by.to_string()));
                self.keeper.list.devices.retain(|row| row.id != device);
                self.grants.retain(|grant| grant.device != device);
                vec![
                    Input::Grants(self.grants.clone()),
                    answer(DevicesAnswer::Revoked),
                ]
            }
        }
    }

    /// A client of `grant`, opened and initialized; its device is let in from now on.
    pub(crate) fn client(&mut self, grant: DeviceGrant) -> ConnId {
        self.next_conn += 1;
        let conn = ConnId::new(self.next_conn);
        self.grants.push(grant.clone());
        self.feed(Input::Client(conn, ClientEvent::Opened(Box::new(grant))));
        let info = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "t", "version": "0" } });
        self.call(conn, "initialize", info).unwrap();
        conn
    }

    /// Sends a request; its one answer, or `None` when none came.
    pub(crate) fn send(
        &mut self,
        conn: ConnId,
        method: &str,
        params: Value,
    ) -> Option<Result<Value, Error>> {
        self.next_req += 1;
        let req = ReqId::new(self.next_req);
        let frame = Inbound::Request {
            req,
            method: method.to_owned(),
            params,
        };
        self.feed(Input::from_client(conn, frame));
        let mut found = Vec::new();
        self.sent.retain(|effect| {
            if let Effect::Client(to, ToClient::Answer { req: of, result }) = effect
                && *to == conn
                && *of == req
            {
                found.push(result.clone());
                return false;
            }
            true
        });
        assert!(found.len() <= 1, "answered more than once: {found:?}");
        found.pop()
    }

    /// Sends a request that must be answered.
    pub(crate) fn call(
        &mut self,
        conn: ConnId,
        method: &str,
        params: Value,
    ) -> Result<Value, Error> {
        self.send(conn, method, params).expect("an answer")
    }

    /// Whether the core closed `conn`.
    pub(crate) fn closed(&self, conn: ConnId) -> bool {
        self.sent
            .iter()
            .any(|effect| matches!(effect, Effect::CloseClient(of) if *of == conn))
    }

    /// The log lines named `event`, taken.
    pub(crate) fn logs(&mut self, event: &str) -> Vec<Log> {
        let mut found = Vec::new();
        self.sent.retain(|effect| {
            if let Effect::Log(log) = effect
                && log.event == event
            {
                found.push(log.clone());
                return false;
            }
            true
        });
        found
    }

    /// Whether the keeper was asked anything since the start.
    pub(crate) fn keeper_untouched(&self) -> bool {
        self.keeper.revoked.is_empty() && self.keeper.invited.is_empty()
    }
}
