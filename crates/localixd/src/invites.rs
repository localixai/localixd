//! The one-time invites a running `serve` holds, by nameplate (hex), in memory only: from `localixd
//! link` over the socket (or `link.invite`), `localixd devices add`, or a browser that manages
//! devices (`_ai.localix/devices/invite`). Each is taken by the first pairing that names it,
//! whether that pairing succeeds or not, so a guess at its key gets one try. Expiry is read at use
//! against the invite's own moment: no timer is armed (E5). Every moment is given, in milliseconds
//! since the Unix epoch, so the struct reads no clock.
//!
//! The link's keeper owns the [`Invites`] and answers the devices calls' invites on its
//! [`InviteDesk`].

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use localixd_config::json::{LinkInvite, TakenInvite};
use localixd_contracts::ext::devices::{DevicesInviteParams, INVITE_MS, INVITE_PROFILE};
use localixd_contracts::ids::DeviceId;
use localixd_contracts::time::Timestamp;
use tokio::sync::{mpsc, oneshot};

use crate::devices::{DevicesError, has_profile};

/// One invite asked of the keeper that holds the invites: its params, who gave it, and where
/// to say until when it is held (or, in words, why not).
#[derive(Debug)]
pub struct InviteAsk {
    /// The invite.
    pub invite: DevicesInviteParams,
    /// The device that gave it.
    pub by: DeviceId,
    /// Until when it is held, or why it is refused.
    pub reply: oneshot::Sender<Result<Timestamp, String>>,
}

/// Where the devices calls hand their invites to the invites' owner (bounded, S6).
pub type InviteDesk = mpsc::Sender<InviteAsk>;

/// An invite as `serve` holds it: one browser may pair under `psk` until `until`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldInvite {
    /// The pairing's pre-shared key.
    pub psk: [u8; 32],
    /// The profile the browser gets.
    pub profile: String,
    /// What to call it; else the name it gives itself.
    pub name: Option<String>,
    /// When it runs out, in milliseconds since the Unix epoch.
    pub until: u64,
    /// The device that gave it, for the access log.
    pub by: DeviceId,
}

/// What taking up `link.invite` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileInvite {
    /// An invite still good, now held.
    Taken,
    /// One run out, only removed.
    Expired,
    /// Text that does not read as an invite, removed too.
    Unreadable,
    /// An invite of a profile `access.toml` cannot grant, removed: the words why.
    Refused(String),
}

impl fmt::Display for FileInvite {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Taken => formatter.write_str("taken"),
            Self::Expired => formatter.write_str("expired"),
            Self::Unreadable => formatter.write_str("unreadable"),
            Self::Refused(why) => formatter.write_str(why),
        }
    }
}

/// The invites held now.
#[derive(Debug)]
pub struct Invites {
    /// The daemon's folder, whose `access.toml` says which profiles an invite may name.
    home: PathBuf,
    held: BTreeMap<String, HeldInvite>,
}

impl Invites {
    /// No invite yet, for the daemon of `home`.
    #[must_use]
    pub const fn new(home: PathBuf) -> Self {
        Self {
            home,
            held: BTreeMap::new(),
        }
    }

    /// Holds an invite given by `by` at `now` for [`INVITE_MS`]; until when.
    ///
    /// # Errors
    /// In words, for a profile `access.toml` does not know, or for the file not read.
    pub fn add(
        &mut self,
        invite: DevicesInviteParams,
        by: &DeviceId,
        now: u64,
    ) -> Result<Timestamp, String> {
        self.add_until(invite, by, now, now.saturating_add(INVITE_MS))
    }

    /// Holds an invite until `until`, as [`Invites::add`].
    fn add_until(
        &mut self,
        invite: DevicesInviteParams,
        by: &DeviceId,
        now: u64,
        until: u64,
    ) -> Result<Timestamp, String> {
        let profile = invite
            .profile
            .as_ref()
            .map_or(INVITE_PROFILE, |profile| profile.as_str())
            .to_owned();
        if !self.knows(&profile)? {
            return Err(format!("no profile {profile} in access.toml"));
        }
        let psk = crate::devices::decode_key(invite.psk.as_str())
            .ok_or_else(|| "the invite's key is not 32 bytes in hex".to_owned())?;
        let moment = Timestamp::from_unix_millis(until)
            .ok_or_else(|| "the invite runs out past the year 9999".to_owned())?;
        self.sweep(now);
        let held = HeldInvite {
            psk,
            profile,
            name: invite.name.map(|name| name.as_str().to_owned()),
            until,
            by: by.clone(),
        };
        self.held.insert(invite.nameplate.as_str().to_owned(), held);
        Ok(moment)
    }

    /// Whether `access.toml` can grant `profile`, read now.
    fn knows(&self, profile: &str) -> Result<bool, String> {
        let config = crate::devices::read_config(&self.home)
            .map_err(|error: DevicesError| error.to_string())?;
        Ok(has_profile(&config, profile))
    }

    /// The invite of `nameplate`, taken at `now`: none when there is none or it ran out.
    pub fn take(&mut self, nameplate: &str, now: u64) -> Option<HeldInvite> {
        self.held
            .remove(nameplate)
            .filter(|invite| invite.until > now)
    }

    /// How many are held and not run out at `now`.
    pub fn size(&mut self, now: u64) -> usize {
        self.sweep(now);
        self.held.len()
    }

    /// Takes up the text of `link.invite`, which the caller has removed: one still good is
    /// held, given by `local`; one run out is only dropped.
    pub fn take_file(&mut self, text: &str, now: u64) -> FileInvite {
        let TakenInvite::Invite(read) = LinkInvite::take(text) else {
            return FileInvite::Unreadable;
        };
        let LinkInvite { invite, until } = *read;
        let Some(until) = until.unix_millis() else {
            return FileInvite::Unreadable;
        };
        if until <= now {
            return FileInvite::Expired;
        }
        match self.add_until(invite, &DeviceId::local(), now, until) {
            Ok(_) => FileInvite::Taken,
            Err(why) => FileInvite::Refused(why),
        }
    }

    /// Drops what ran out, when another is added or counted.
    fn sweep(&mut self, now: u64) {
        self.held.retain(|_, invite| invite.until > now);
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code: a broken fixture is the test's failure"
)]
#[path = "invites/tests.rs"]
mod tests;
