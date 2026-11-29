//! `localixd link`, `unlink` and `identity`: pair this machine with a code, write what pairing gave
//! in the order a running daemon takes it up, say whether it did; take the link away; print the
//! machine's key fingerprint. What each prints and its exit code are the command's contract.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use localixd_config::daemon::{DaemonSettings, Link, LinkUrl};
use localixd_config::json::LinkInvite;
use localixd_contracts::ext::devices::{DevicesInviteParams, INVITE_MS};
use localixd_contracts::time::Timestamp;
use localixd_e2e::PairingCode;
use localixd_link::status::{LinkStatus, State};

use crate::link::files;
use crate::pair::{self, PairBody, Paired};

mod wait;

/// How to start the daemon: a foreground process the person keeps running (tmux, screen).
const START_HINT: &str = "start localixd: localixd serve";

/// What the command line asked of the link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkCommand {
    /// `link <code> [--service] [--name]`, or `link --status`.
    Link {
        /// The code.
        code: Option<String>,
        /// `--status`.
        status: bool,
        /// `--service`.
        service: Option<String>,
        /// `--name`.
        name: Option<String>,
    },
    /// `unlink`.
    Unlink,
    /// `identity`.
    Identity,
}

/// One line on stdout; nothing more can be said when it is gone.
fn say(text: &str) {
    drop(writeln!(std::io::stdout(), "{text}"));
}

/// Runs the command; its exit code (a refusal said on stderr, exit 1; a missing code, exit 2).
pub fn run(command: LinkCommand) -> ExitCode {
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let outcome = runtime
        .map_err(|error| error.to_string())
        .and_then(|runtime| {
            let home = crate::boot::home(&env).map_err(|error| error.to_string())?;
            runtime.block_on(async {
                match command {
                    LinkCommand::Link { status: true, .. } => link_status(&home).await,
                    LinkCommand::Link { code: None, .. } => Ok(2),
                    LinkCommand::Link {
                        code: Some(code),
                        service,
                        name,
                        ..
                    } => {
                        let named = service
                            .as_deref()
                            .or(env.get("LOCALIXD_SERVICE").map(String::as_str));
                        link_machine(&home, &env, &code, named, name.as_deref()).await
                    }
                    LinkCommand::Unlink => unlink(&home).await,
                    LinkCommand::Identity => identity(&home),
                }
            })
        });
    match outcome {
        Ok(2) => {
            let said = "a code, please: localixd link XXXX-XXXX-XXXX (or --status)";
            drop(writeln!(std::io::stderr(), "{said}"));
            ExitCode::from(2)
        }
        Ok(code) => ExitCode::from(code),
        Err(said) => {
            drop(writeln!(std::io::stderr(), "{said}"));
            ExitCode::from(1)
        }
    }
}

/// The nameplate and pre-shared key of a typed code, as an invite of the owner's profile.
fn invite_of(typed: &str) -> Result<DevicesInviteParams, String> {
    let code = PairingCode::parse(typed).map_err(|_not| {
        format!("{typed} is not a code: it is 12 letters and digits, XXXX-XXXX-XXXX")
    })?;
    let keys = code.keys();
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .fold(String::with_capacity(64), |mut out, byte| {
                let _infallible = write!(out, "{byte:02x}");
                out
            })
    };
    let value = serde_json::json!({
        "nameplate": keys.nameplate.to_string(),
        "psk": hex(keys.psk.as_bytes()),
        "profile": localixd_contracts::ext::devices::OWNER_PROFILE,
    });
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// `localixd link <code>`: pairs, writes the link, and says whether the daemon took it up.
async fn link_machine(
    home: &Path,
    env: &std::collections::BTreeMap<String, String>,
    code: &str,
    service: Option<&str>,
    name: Option<&str>,
) -> Result<u8, String> {
    let service = pair::service_of(service, None).map_err(|error| error.to_string())?;
    let invite = invite_of(code)?;
    let facts = crate::machine::facts()
        .await
        .ok_or_else(|| "the machine's name could not be read".to_owned())?;
    let body = PairBody {
        nameplate: invite.nameplate.as_str().to_owned(),
        name: name.map_or_else(
            || facts.name.as_str().to_owned(),
            |name| name.trim().to_owned(),
        ),
        hostname: facts.hostname,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        home: env.get("HOME").cloned().unwrap_or_default(),
    };
    let client = localixd_http::Client::new(pair::PAIR_DEADLINE);
    let paired = pair::pair(&client, &service, &body)
        .await
        .map_err(|error| error.to_string())?;
    let running = write_link(home, &paired, invite).await?;
    // The service by its address, the one thing a person may need to tell apart; the key's
    // fingerprint, which the browser shows once it pairs.
    say(&format!("connected to {}", files::host_of(&paired.url)));
    let identity = crate::identity::ensure(home).map_err(|error| error.to_string())?;
    say(&format!(
        "this machine's key: {}",
        crate::identity::fingerprint(&identity)
    ));
    if !running {
        say(START_HINT);
        return Ok(0);
    }
    let up = wait::link_up(home, &paired.url, Duration::from_secs(10)).await;
    say(if up {
        "connected: this machine is online; the browser that made the code pairs with it now"
    } else {
        "not connected yet: localixd link --status says why"
    });
    Ok(0)
}

/// Writes what pairing gave, in the order a running daemon can take it up as it goes: the
/// credential, the identity (made on the first link), the invite of the browser that made the
/// code (handed to the running `serve` over its socket, else left in `link.invite`), then
/// `[link]`, the change it watches for. Whether a `serve` took the invite.
async fn write_link(
    home: &Path,
    paired: &Paired,
    invite: DevicesInviteParams,
) -> Result<bool, String> {
    let private = |name: &str, text: &str| {
        localixd_fs::builds::replace_private(&home.join(name), text.as_bytes())
            .map_err(|error| error.to_string())
    };
    private(files::LINK_TOKEN, &format!("{}\n", paired.token))?;
    crate::identity::ensure(home).map_err(|error| error.to_string())?;
    let running = crate::invite_serve::invite_serve(home, &invite)
        .await?
        .is_some();
    if !running {
        let until = files::unix_millis().saturating_add(INVITE_MS);
        let until = Timestamp::from_unix_millis(until).ok_or("the clock is past 9999")?;
        let left = LinkInvite { invite, until }
            .print()
            .map_err(|e| e.to_string())?;
        private(files::LINK_INVITE, &left)?;
    }
    let settings = home.join(files::DAEMON_TOML);
    let text = read_optional(&settings)?;
    let url = LinkUrl::try_from(paired.url.clone()).map_err(|error| error.to_string())?;
    let edited = DaemonSettings::edit_link(&text, Some(&Link { url }))
        .map_err(|error| format!("{}: {error}", settings.display()))?;
    private(files::DAEMON_TOML, &edited.text)?;
    Ok(running)
}

/// The text of a file, empty when it is not there.
fn read_optional(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// `localixd unlink`: `[link]` out first, so a running daemon closes it, then its credential.
async fn unlink(home: &Path) -> Result<u8, String> {
    let settings = home.join(files::DAEMON_TOML);
    let text = read_optional(&settings)?;
    let read =
        DaemonSettings::parse(&text).map_err(|error| format!("{}: {error}", settings.display()))?;
    if read.link.is_some() {
        let edited = DaemonSettings::edit_link(&text, None).map_err(|error| error.to_string())?;
        localixd_fs::builds::replace_private(&settings, edited.text.as_bytes())
            .map_err(|error| error.to_string())?;
    }
    match std::fs::remove_file(home.join(files::LINK_TOKEN)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    if read.link.is_none() {
        say("not connected");
        return Ok(0);
    }
    say(if wait::answers(home).await {
        "disconnected; localixd lets go of the service now"
    } else {
        "disconnected"
    });
    Ok(0)
}

/// `localixd link --status`: exit 0 when the link is up, else 1.
async fn link_status(home: &Path) -> Result<u8, String> {
    let settings = home.join(files::DAEMON_TOML);
    let read = DaemonSettings::parse(&read_optional(&settings)?)
        .map_err(|error| format!("{}: {error}", settings.display()))?;
    let Some(link) = read.link else {
        say("not connected: localixd link <code> connects this machine");
        return Ok(1);
    };
    let url = link.url.as_str();
    say(&format!("service: {} ({url})", files::host_of(url)));
    if !wait::answers(home).await {
        say(&format!(
            "not connected: localixd is not running; {START_HINT}"
        ));
        return Ok(1);
    }
    let status = wait::read_status(home);
    let same = status
        .as_ref()
        .filter(|status| status.url.as_deref() == Some(url));
    let state = |status: &LinkStatus| match status.state {
        State::Off => None,
        State::Up => Some("up"),
        State::Down => Some("down"),
    };
    match same.and_then(|status| state(status).map(|state| (state, status))) {
        None => say("connecting: localixd has not taken the code up yet"),
        Some((state, status)) => say(&format!(
            "connection: {state} since {}",
            since(status.since.as_str())
        )),
    }
    if let Some(error) = status
        .as_ref()
        .and_then(|status| status.last_error.as_ref())
    {
        say(&format!(
            "last error: {} ({})",
            error.reason,
            error.at.as_str()
        ));
    }
    Ok(u8::from(
        !same.is_some_and(|status| status.state == State::Up),
    ))
}

/// A moment as `link --status` says it: `2026-11-28 10:00:00 UTC`.
fn since(at: &str) -> String {
    let spaced = at.replacen('T', " ", 1);
    match spaced.rfind('.') {
        Some(dot) if spaced.ends_with('Z') => {
            format!("{} UTC", spaced.get(..dot).unwrap_or(&spaced))
        }
        _ => spaced,
    }
}

/// `localixd identity`.
fn identity(home: &Path) -> Result<u8, String> {
    match crate::identity::read(home).map_err(|error| error.to_string())? {
        None => {
            say("no key yet: localixd link makes it");
            Ok(1)
        }
        Some(identity) => {
            say(&crate::identity::fingerprint(&identity));
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_moment_reads_as_utc() {
        assert_eq!(since("2026-11-28T10:00:00.123Z"), "2026-11-28 10:00:00 UTC");
        assert_eq!(
            files::host_of("wss://r.example:8443/daemon/link"),
            "r.example:8443"
        );
    }

    #[test]
    fn a_code_that_cannot_be_one_is_refused_before_anything_is_sent() {
        let said = invite_of("not-a-code").unwrap_err();
        assert!(said.starts_with("not-a-code is not a code"), "{said}");
        let code = PairingCode::generate().unwrap().to_string();
        let invite = invite_of(&code).unwrap();
        assert_eq!(invite.nameplate.as_str().len(), 32);
    }
}
