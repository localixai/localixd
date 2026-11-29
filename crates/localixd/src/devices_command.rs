//! `localixd devices …`: list the devices that may connect, show what one may do, pair a browser
//! with a one-time code the running `serve` holds or a program with a token, change a device's
//! entry and lists, revoke one, read `access.log`. Each prints its lines on stdout; a refusal is
//! said on stderr with exit 1.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use localixd_contracts::access::{Capability, Decision, DeviceGrant};
use localixd_contracts::ext::devices::{DevicesInviteParams, INVITE_PROFILE};
use localixd_contracts::ids::{DeviceId, HarnessId};
use localixd_e2e::PairingCode;
use serde_json::json;

use crate::devices::{
    DeviceLine, add_device, capability_name, device_lines, revoke_device, rule_device, set_device,
};

/// A new expiry: none, or a day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expiry {
    /// `--expires never`: the expiry taken away.
    Never,
    /// `--expires <YYYY-MM-DD>`.
    On(String),
}

/// What `devices add --token` and `devices set` change; what is not given stays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// `--name`.
    pub name: Option<String>,
    /// `--profile`.
    pub profile: Option<String>,
    /// `--folders`, comma separated.
    pub folders: Option<Vec<String>>,
    /// `--harnesses`, comma separated.
    pub harnesses: Option<Vec<String>>,
    /// `--expires`.
    pub expires: Option<Expiry>,
}

/// Which of a device's lists `allow`, `ask` or `deny` puts capabilities on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleList {
    /// `allow`.
    Allow,
    /// `ask`.
    Ask,
    /// `deny`.
    Deny,
}

/// The `devices` group.
#[derive(Debug)]
pub enum DevicesCommand {
    /// Every device: id, name, profile, expiry, tokens, a browser's key, last seen.
    List {
        /// As JSON.
        json: bool,
    },
    /// What a device may do now, every capability decided.
    Show {
        /// A device id.
        id: String,
    },
    /// A browser with a one-time code, or with `--token` a program on the TCP port.
    Add {
        /// What to call it (needed with `--token`).
        name: Option<String>,
        /// A program with a token, not a browser.
        token: bool,
        /// Its profile and, with `--token`, its folders, harnesses and expiry.
        changes: Changes,
    },
    /// A device's name, profile, folders, agents or expiry.
    Set {
        /// A device id.
        id: String,
        /// What changes.
        changes: Changes,
    },
    /// Capabilities for one device, over its profile.
    Rule {
        /// A device id.
        id: String,
        /// Which list.
        list: RuleList,
        /// The capabilities, as words.
        capabilities: Vec<String>,
    },
    /// Remove a device, its tokens and its browser key.
    Revoke {
        /// A device id.
        id: String,
    },
    /// Connections, refusals and revokes, oldest first.
    Log {
        /// Only this device.
        id: Option<String>,
    },
}

fn say(text: &str) {
    drop(writeln!(std::io::stdout(), "{text}"));
}

/// Runs one `devices` command; its exit code.
pub fn run(command: DevicesCommand) -> ExitCode {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let done = crate::boot::home(&env)
        .map_err(|error| error.to_string())
        .and_then(|home| match command {
            DevicesCommand::List { json } => list(&home, json),
            DevicesCommand::Show { id } => show(&home, &env, &id),
            DevicesCommand::Add {
                name,
                token: true,
                changes,
            } => add_token(&home, name, &changes),
            DevicesCommand::Add {
                name,
                token: false,
                changes,
            } => add(&home, name, changes.profile),
            DevicesCommand::Set { id, changes } => {
                set_device(&home, &id, &changes).map_err(|error| error.to_string())
            }
            DevicesCommand::Rule {
                id,
                list,
                capabilities,
            } => rule_device(&home, &id, list, &capabilities).map_err(|error| error.to_string()),
            DevicesCommand::Revoke { id } => revoke(&home, &id),
            DevicesCommand::Log { id } => {
                log(&home, id.as_deref());
                Ok(())
            }
        });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(said) => {
            drop(writeln!(std::io::stderr(), "{said}"));
            ExitCode::from(1)
        }
    }
}

/// One device as the table shows it.
fn row_text(line: &DeviceLine) -> String {
    let expires = line.expires.as_ref().map_or("-", |day| day.as_str());
    let key = line.key.as_deref().unwrap_or("-");
    let seen = line.last_seen.as_ref().map_or("-", |at| at.as_str());
    format!(
        "{:<20} {:<20} {:<10} {expires:<10} {:<2} {key:<19} {seen}",
        line.id.as_str(),
        line.name,
        line.profile,
        line.tokens,
    )
}

fn list(home: &Path, json: bool) -> Result<(), String> {
    let lines = device_lines(home).map_err(|error| error.to_string())?;
    if json {
        let text = serde_json::to_string_pretty(&lines).map_err(|error| error.to_string())?;
        say(&text);
        return Ok(());
    }
    for line in &lines {
        say(&row_text(line));
    }
    Ok(())
}

/// What `devices show` prints of a grant: its capabilities by decision, in the contract's order,
/// and its folders and harnesses.
fn grant_text(grant: &DeviceGrant) -> Vec<String> {
    let by = |decision: Decision| {
        let names: Vec<String> = Capability::ALL
            .into_iter()
            .filter(|capability| grant.decisions.of(*capability) == decision)
            .map(capability_name)
            .collect();
        if names.is_empty() {
            "-".to_owned()
        } else {
            names.join(" ")
        }
    };
    let folders = grant
        .folders
        .as_ref()
        .map_or_else(|| "every folder".to_owned(), |folders| folders.join(" "));
    let harnesses = grant.harnesses.as_ref().map_or_else(
        || "every harness".to_owned(),
        |harnesses| {
            let ids: Vec<&str> = harnesses.iter().map(HarnessId::as_str).collect();
            ids.join(" ")
        },
    );
    vec![
        format!("{} ({})", grant.device.as_str(), grant.name),
        format!("  allow: {}", by(Decision::Allow)),
        format!("  ask:   {}", by(Decision::Ask)),
        format!("  deny:  {}", by(Decision::Deny)),
        format!("  folders:   {folders}"),
        format!("  harnesses: {harnesses}"),
    ]
}

fn show(home: &Path, env: &BTreeMap<String, String>, id: &str) -> Result<(), String> {
    let nothing = || format!("{id} may do nothing: not listed, expired, or an unknown profile");
    // Access is read whole here, the owner's token with it (made when missing).
    crate::listen::owner_token(home, crate::log::Logger::from_settings(env))?;
    let access = crate::access::AccessFile::read(home, env).map_err(|error| error.to_string())?;
    let device = DeviceId::try_from(id.to_owned()).map_err(|_unlike| nothing())?;
    let grant = access.grant(&device).ok_or_else(nothing)?;
    for line in grant_text(&grant) {
        say(&line);
    }
    Ok(())
}

/// A program on the TCP port: its entry, its token shown once, and where it connects.
fn add_token(home: &Path, name: Option<String>, changes: &Changes) -> Result<(), String> {
    let name = name
        .filter(|name| !name.is_empty())
        .ok_or_else(|| "a name, please: localixd devices add <name> --token".to_owned())?;
    let added = add_device(home, &name, changes).map_err(|error| error.to_string())?;
    let (id, profile) = (added.id.as_str(), &added.profile);
    say(&format!(
        "added {id} with profile {profile}; its token, shown only now:"
    ));
    say(&added.token);
    say(&added.address.map_or_else(
        || "no TCP port is set: add [listen] tcp = \"127.0.0.1:7787\" to daemon.toml".to_owned(),
        |address| {
            format!(
                "connect: {address} with \"Authorization: Bearer <token>\" (a browser: POST \
                 /ticket with it, then ?ticket=)"
            )
        },
    ));
    Ok(())
}

fn revoke(home: &Path, id: &str) -> Result<(), String> {
    // An id of a shape no file can hold names no device.
    let device = DeviceId::try_from(id.to_owned()).map_err(|_unlike| format!("no device {id}"))?;
    let tokens = revoke_device(home, &device).map_err(|error| error.to_string())?;
    let plural = if tokens == 1 { "" } else { "s" };
    say(&format!("revoked {id} ({tokens} token{plural})"));
    Ok(())
}

/// `access.log`'s entries, oldest first, those of one device when named.
fn log(home: &Path, id: Option<&str>) {
    for entry in crate::access_log::read(home, id) {
        if let Some(line) = entry.shown() {
            say(&line);
        }
    }
}

/// A one-time code for one more browser, held by the running `serve`, shown once: only a
/// running `serve` can hold it, so none is left on disk.
fn add(home: &Path, name: Option<String>, profile: Option<String>) -> Result<(), String> {
    let code = PairingCode::generate().map_err(|error| error.to_string())?;
    let keys = code.keys();
    let profile = profile.unwrap_or_else(|| INVITE_PROFILE.to_owned());
    let mut invite = json!({
        "nameplate": keys.nameplate.to_string(),
        "psk": crate::devices::encode_hex(keys.psk.as_bytes()),
        "profile": profile,
    });
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        invite["name"] = json!(name);
    }
    let invite: DevicesInviteParams =
        serde_json::from_value(invite).map_err(|error| error.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let held = runtime.block_on(crate::invite_serve::invite_serve(home, &invite))?;
    let Some(until) = held else {
        return Err(
            "localixd is not running: start it (localixd serve), then add the browser".to_owned(),
        );
    };
    say(&format!(
        "in the service, add this browser and type: {code}"
    ));
    say(&format!(
        "good until {until}; it pairs one browser, as {profile}"
    ));
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_padded_to_its_columns() {
        let line = DeviceLine {
            id: DeviceId::local(),
            name: "This machine".to_owned(),
            profile: "owner".to_owned(),
            expires: None,
            tokens: 0,
            key: None,
            created: None,
            last_seen: None,
        };
        let expected = format!(
            "{}{}{}{}{}{}-",
            "local                ",
            "This machine         ",
            "owner      ",
            "-          ",
            "0  ",
            "-                   ",
        );
        assert_eq!(row_text(&line), expected);
    }
}
