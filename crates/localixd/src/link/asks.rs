//! What a stream's handshake asks the keeper: which device a browser's key is, the invite of a
//! nameplate (taken once), and making a paired browser a device, whose files are written off the
//! task and whose grant is answered once they are read back; and the invite `localixd link` left in
//! `link.invite`, taken up as it appears.

use crate::access_log::{AccessEvent, Via};
use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ids::DeviceId;
use localixd_core::{Level, Log};
use tokio::sync::oneshot;

use super::keeper::{Keeper, blocking};
use super::{Ask, KeeperMail, files};
use crate::devices::AccessView;

impl Keeper {
    /// What a stream's handshake asks: answered from what the keeper holds, at once; a paired
    /// browser's files are written off the task and its grant answered once they are read back.
    pub(super) fn answer(&mut self, ask: Ask) {
        match ask {
            Ask::Identify { key, reply } => drop(reply.send(self.view.device_of(&key))),
            Ask::Invite { nameplate, reply } => {
                drop(reply.send(self.invites.take(&nameplate, files::unix_millis())));
            }
            Ask::Enrol {
                key,
                name,
                invite,
                reply,
            } => {
                let (home, env, own, log) = (
                    self.home.clone(),
                    self.env.clone(),
                    self.own.clone(),
                    self.log,
                );
                tokio::spawn(async move {
                    let by = invite.by.clone();
                    let result = blocking(move || {
                        let device =
                            crate::devices::add_browser(&home, &key, &name, &invite.profile)
                                .map_err(|error| error.to_string())?;
                        let view = crate::devices::read_view(&home, &env)
                            .map_err(|error| error.to_string())?;
                        Ok((Box::new(view), device))
                    })
                    .await;
                    if let Ok((_, device)) = &result {
                        log.access(&AccessEvent::Paired {
                            device: device.to_string(),
                            via: Via::Link,
                            reason: format!("invited by {by}"),
                        });
                    }
                    drop(own.send(KeeperMail::Enrolled { result, reply }).await);
                });
            }
        }
    }

    /// A paired browser's files are written: access as it reads now, and the device's grant.
    pub(super) fn enrolled(
        &mut self,
        result: Result<(Box<AccessView>, DeviceId), String>,
        reply: oneshot::Sender<Result<DeviceGrant, String>>,
    ) {
        let granted = result.and_then(|(view, device)| {
            self.view = *view;
            self.view
                .grants
                .iter()
                .find(|grant| grant.device == device)
                .cloned()
                .ok_or_else(|| format!("{device} is paired but has no grant"))
        });
        drop(reply.send(granted));
    }

    /// Takes up an invite `localixd link` left in `link.invite`, and says what it found.
    pub(super) async fn take_invite(&mut self) {
        let home = self.home.clone();
        let found = match blocking(move || files::take_invite(&home)).await {
            Ok(Some(text)) => self.invites.take_file(&text, files::unix_millis()),
            Ok(None) => return,
            Err(error) => {
                let said = Log::new(Level::Warn, "link.invite").with("error", error);
                return self.log.write(&said);
            }
        };
        self.log
            .write(&Log::new(Level::Info, "link.invite").with("found", found));
    }
}
