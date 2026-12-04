//! A harness a client adds by its command, written into the person's `harnesses.toml` as a whole
//! entry, and one taken out of it (`_ai.localix/harnesses/add` with `command`,
//! `harnesses/remove`). The entry is data like any other (D1): its id, name, argv and variables as
//! the client gave them, and its command as the one it `requires`, so one not found here reads
//! `missing` rather than failing at its first start. The file keeps the person's comments and
//! other entries (`localixd_config::harnesses::UserConfig::with_defined`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use localixd_config::harnesses::{EntryEditError, UserConfig};
use localixd_contracts::ext::manage::HarnessCommand;
use localixd_contracts::ids::HarnessId;
use localixd_contracts::wire::NonEmpty;
use localixd_core::ChangeFailure;
use localixd_harness::definition::HarnessDefinition;
use serde_json::json;

use crate::added::{self, AddError};

fn config_path(home: &Path) -> PathBuf {
    home.join("harnesses.toml")
}

/// `harnesses.toml`'s text, the empty text when there is none.
fn read(path: &Path) -> Result<String, ChangeFailure> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(ChangeFailure::Failed(format!(
            "{}: {error}",
            path.display()
        ))),
    }
}

fn write(path: &Path, text: &str) -> Result<(), ChangeFailure> {
    localixd_fs::builds::replace_private(path, text.as_bytes())
        .map_err(|error| ChangeFailure::Failed(format!("{}: {error}", path.display())))
}

/// An edit refused as asked, or one the person's file did not allow.
fn edit_failure(error: &EntryEditError) -> ChangeFailure {
    match error {
        EntryEditError::Taken { .. }
        | EntryEditError::NotWhole { .. }
        | EntryEditError::Absent(_) => ChangeFailure::Refused(error.to_string()),
        EntryEditError::Config(_) | EntryEditError::Unplaced => {
            ChangeFailure::Failed(format!("harnesses.toml: {error}"))
        }
    }
}

/// The definition the entry says: the client's command, which it also `requires`.
fn definition(
    id: &HarnessId,
    command: &HarnessCommand,
) -> Result<HarnessDefinition, ChangeFailure> {
    let argv: Vec<&str> = command.argv.args().iter().map(NonEmpty::as_str).collect();
    let mut value = json!({
        "id": id,
        "name": command.name,
        "argv": argv,
        "requires": [{ "command": argv.first() }],
    });
    if let Some(env) = &command.env {
        value["env"] = json!(env);
    }
    serde_json::from_value(value)
        .map_err(|error| ChangeFailure::Refused(format!("{id}: not a harness definition: {error}")))
}

/// Writes the harness `id` run by `command` into `harnesses.toml`; what the person should know of
/// it, a line each.
///
/// # Errors
/// [`ChangeFailure::Refused`] for an id another source or entry gives (with `force`, only a whole
/// entry of the file is replaced) or a command that is no definition; [`ChangeFailure::Failed`]
/// when the files cannot be read or written.
pub async fn define(
    home: &Path,
    env: &BTreeMap<String, String>,
    id: &HarnessId,
    command: &HarnessCommand,
    force: bool,
) -> Result<Vec<String>, ChangeFailure> {
    let definition = definition(id, command)?;
    let path = config_path(home);
    let text = read(&path)?;
    let whole = UserConfig::parse(&text)
        .map_err(|error| ChangeFailure::Failed(format!("harnesses.toml: {error}")))?
        .entry(id)
        .is_some_and(|entry| entry.kind() == localixd_config::harnesses::EntryKind::Define);
    let installed =
        added::read_installed(home).map_err(|error| ChangeFailure::Failed(error.to_string()))?;
    let detected = crate::registry::detected_at_start(home, env).await;
    let elsewhere = (installed.definitions().iter().chain(&detected)).any(|each| &each.id == id);
    if elsewhere && !(force && whole) {
        return Err(ChangeFailure::Refused(format!(
            "{id} is a harness already, added from the registry or found on this machine; \
             choose another id"
        )));
    }
    let edited = UserConfig::with_defined(&text, &definition, force)
        .map_err(|error| edit_failure(&error))?;
    write(&path, &edited)?;
    Ok(found(env, &definition).into_iter().collect())
}

/// Why the harness will read `missing`, when its command is not found here.
fn found(env: &BTreeMap<String, String>, definition: &HarnessDefinition) -> Option<String> {
    let command = definition.argv.args().first()?.as_str();
    let cwd = std::env::current_dir().unwrap_or_else(|_unknown| PathBuf::from("/"));
    let path = env.get("PATH").map(String::as_str);
    let at = localixd_fs::command::find_command(command, path, &cwd);
    at.is_none().then(|| {
        format!(
            "{command} is not found here, so {} reads missing until it is installed",
            definition.id
        )
    })
}

/// Takes the harness `id` away: a whole entry of `harnesses.toml` out of the file, else an agent
/// added from the registry with its builds (`added::remove`).
///
/// # Errors
/// [`ChangeFailure::Refused`] for an id that is neither (an `extends` or `disabled` entry, one
/// found on this machine, one unknown); [`ChangeFailure::Failed`] when the files cannot be read
/// or written.
pub fn remove(home: &Path, id: &HarnessId) -> Result<(), ChangeFailure> {
    let path = config_path(home);
    let text = read(&path)?;
    let not_whole = match UserConfig::without_defined(&text, id) {
        Ok(edited) => return write(&path, &edited),
        Err(error @ EntryEditError::NotWhole { .. }) => Some(error),
        Err(EntryEditError::Absent(_)) => None,
        Err(error) => return Err(edit_failure(&error)),
    };
    let installed =
        added::read_installed(home).map_err(|error| ChangeFailure::Failed(error.to_string()))?;
    let added = installed.definitions().iter().any(|each| &each.id == id);
    match not_whole {
        Some(error) if !added => Err(edit_failure(&error)),
        Some(_) | None => added::remove(home, id.as_str())
            .map(|_said| ())
            .map_err(crate::manage::failure),
    }
}

/// `localixd harness remove`: [`remove`], the one path `harnesses/remove` takes too, said to the
/// person as the command line does.
///
/// # Errors
/// [`AddError::Refused`] for what [`remove`] refuses or an `id` that is none; [`AddError::Failed`]
/// when the files cannot be read or written.
pub fn remove_named(home: &Path, id: &str) -> Result<String, AddError> {
    let parsed = HarnessId::try_from(id.to_owned())
        .map_err(|_invalid| AddError::Refused(format!("{id} is not an agent id")))?;
    remove(home, &parsed).map_err(|failure| match failure {
        ChangeFailure::Refused(why) => AddError::Refused(why),
        ChangeFailure::Failed(why) => AddError::Failed(why),
    })?;
    Ok(format!("removed {id}\n"))
}
