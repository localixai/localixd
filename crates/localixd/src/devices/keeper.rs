//! The shell's keeper of devices (`invite`, `devices`, `revoke`): each
//! [`Effect::Devices`](localixd_core::Effect::Devices) carried out on a task of its own, the files
//! read and written on a blocking thread (async-spawn-blocking), the answer mailed back as
//! [`Input::Devices`]. A revoke reads the grants again and mails them ([`Input::Grants`]) before
//! its answer, so the revoked device's connections close first: one that revokes itself gets no
//! answer, its connection closed before it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use localixd_contracts::frame::AskId;
use localixd_core::{DevicesAnswer, DevicesAsk, Input, Level, Log};
use tokio::sync::oneshot;
use tokio::task::JoinSet;

use super::{list_devices, revoke_device};
use crate::access::AccessFile;
use crate::adapters::Mailbox;
use crate::invites::{InviteAsk, InviteDesk};
use crate::log::Logger;
use crate::shell::Mail;

/// What a daemon run by `serve` keeps devices with: its folder, its environment (for `~` in
/// `access.toml`), and the desk of the invites' owner (the link's keeper), when it runs one.
#[derive(Debug, Clone)]
pub struct DevicesKeeper {
    /// The daemon's folder.
    pub home: PathBuf,
    /// The daemon's environment.
    pub env: BTreeMap<String, String>,
    /// Where invites are handed to the link's keeper; none when nothing holds invites.
    pub desk: Option<InviteDesk>,
}

/// What the adapters carry the devices calls with: the mailbox the answers go to, the log, and
/// the keeper once `serve` gives one (none, as for `acp --embedded`: the daemon keeps none).
#[derive(Debug, Clone)]
pub struct DevicesLink {
    mailbox: Mailbox,
    log: Logger,
    keeper: Option<DevicesKeeper>,
}

impl DevicesLink {
    /// No keeper yet.
    #[must_use]
    pub const fn new(mailbox: Mailbox, log: Logger) -> Self {
        Self {
            mailbox,
            log,
            keeper: None,
        }
    }

    /// Serves the devices calls with `keeper` from now on.
    pub fn serve(&mut self, keeper: DevicesKeeper) {
        self.keeper = Some(keeper);
    }

    /// Carries out one devices call on a task of `tasks`.
    pub fn call(&self, tasks: &mut JoinSet<()>, ask: AskId, call: DevicesAsk) {
        let (mailbox, keeper) = (self.mailbox.clone(), self.keeper.clone());
        tasks.spawn(keep(mailbox, keeper, self.log, ask, call));
    }
}

/// What a devices call is told when no keeper runs (`acp --embedded`).
const NO_DEVICES: &str = "this daemon keeps no devices: run localixd serve";
/// What an invite is told when nothing takes invites.
const NO_INVITES: &str = "this daemon takes no invites: run localixd serve";

/// Carries out `call` with `keeper` (none: the daemon keeps no devices) and mails the answer.
async fn keep(
    mailbox: Mailbox,
    keeper: Option<DevicesKeeper>,
    log: Logger,
    ask: AskId,
    call: DevicesAsk,
) {
    let answer = match (keeper, call) {
        (None, DevicesAsk::List | DevicesAsk::Revoke { .. }) => unavailable(NO_DEVICES),
        (None, DevicesAsk::Invite { .. }) => unavailable(NO_INVITES),
        (Some(keeper), DevicesAsk::List) => {
            let home = keeper.home;
            match tokio::task::spawn_blocking(move || list_devices(&home)).await {
                Ok(Ok(list)) => DevicesAnswer::Listed(Box::new(list)),
                Ok(Err(error)) => unavailable(&error.to_string()),
                Err(error) => unavailable(&error.to_string()),
            }
        }
        (Some(keeper), DevicesAsk::Revoke { device, .. }) => {
            revoke(&mailbox, keeper, log, device).await
        }
        (Some(keeper), DevicesAsk::Invite { invite, by }) => match keeper.desk {
            None => unavailable(NO_INVITES),
            Some(desk) => invite_on(&desk, *invite, by).await,
        },
    };
    drop(mailbox.send(Mail::Input(Input::Devices(ask, answer))).await);
}

fn unavailable(why: &str) -> DevicesAnswer {
    DevicesAnswer::Unavailable(why.to_owned())
}

/// Revokes `device`, then mails every device's grant as the files say now.
async fn revoke(
    mailbox: &Mailbox,
    keeper: DevicesKeeper,
    log: Logger,
    device: localixd_contracts::ids::DeviceId,
) -> DevicesAnswer {
    let DevicesKeeper { home, env, .. } = keeper;
    let done = tokio::task::spawn_blocking(move || {
        revoke_device(&home, &device)?;
        // A file that does not read back leaves the grants to the watch.
        Ok::<_, super::DevicesError>(AccessFile::read(&home, &env).map(|file| file.grants()))
    })
    .await;
    match done {
        Ok(Ok(Ok(grants))) => {
            drop(mailbox.send(Mail::Input(Input::Grants(grants))).await);
            DevicesAnswer::Revoked
        }
        Ok(Ok(Err(error))) => {
            log.write(&Log::new(Level::Warn, "access.unreadable").with("error", error));
            DevicesAnswer::Revoked
        }
        Ok(Err(error)) => unavailable(&error.to_string()),
        Err(error) => unavailable(&error.to_string()),
    }
}

/// Hands an invite to the invites' owner and waits for its word.
async fn invite_on(
    desk: &InviteDesk,
    invite: localixd_contracts::ext::devices::DevicesInviteParams,
    by: localixd_contracts::ids::DeviceId,
) -> DevicesAnswer {
    let (reply, said) = oneshot::channel();
    if desk.send(InviteAsk { invite, by, reply }).await.is_err() {
        return unavailable(NO_INVITES);
    }
    match said.await {
        Ok(Ok(until)) => DevicesAnswer::Invited(until),
        Ok(Err(why)) => DevicesAnswer::Refused(why),
        Err(_gone) => unavailable(NO_INVITES),
    }
}
