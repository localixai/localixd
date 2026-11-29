//! The calls of the live scenario whose shapes differ between ACP versions, each made in the
//! version the run speaks ([`Config::acp`](super::Config::acp)) from that version's typed SDK
//! values: v2 here, stable v1 in [`v1`]. What comes back is read into the few facts the scenario
//! uses ([`Choice`], [`Opened`], [`Page`], [`Prompted`]), so the steps, the options and the list
//! are one path whichever version carries them.

mod v1;

use super::client::Client;
use super::wire::WireError;
use crate::Version;
use localixd_contracts::ProtocolVersion;
use localixd_contracts::acp::{
    ClientCapabilities, CloseSessionRequest, ContentBlock, Implementation, InitializeRequest,
    ListSessionsRequest, Meta, NewSessionRequest, PromptRequest, ResumeSessionRequest,
    SessionConfigKind, SessionConfigOption, SessionConfigOptionValue, SessionConfigSelectOptions,
    SetSessionConfigOptionRequest,
};
use localixd_contracts::meta::advertisement;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The client the live check says it is.
const NAME: &str = "localixd-live";

/// A select option of a session as the scenario reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    /// Its id (v2 `configId`, v1 `id`).
    pub(crate) id: String,
    /// Its category as the wire writes it (`model`, `thought_level`, …).
    pub(crate) category: Option<String>,
    /// Every value it offers, groups flattened.
    pub(crate) values: Vec<String>,
    /// Its current value.
    pub(crate) current: String,
}

/// A session made: its id and its select options.
#[derive(Debug, Clone)]
pub(crate) struct Opened {
    /// The session's id.
    pub(crate) id: String,
    /// Its select options.
    pub(crate) choices: Vec<Choice>,
}

/// One page of `session/list`.
#[derive(Debug, Clone)]
pub(crate) struct Page {
    /// The sessions' ids.
    pub(crate) ids: Vec<String>,
    /// Where the next page starts, when there is one.
    pub(crate) next: Option<String>,
    /// The answer's `_meta` (where the daemon's `ai.localix/list` is).
    pub(crate) meta: Option<Meta>,
}

/// What a prompt's answer said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Prompted {
    /// An error, or an answer that did not parse (a finding each).
    Refused,
    /// v2: the prompt was inserted; its turn goes on until `state_update` idle.
    Inserted,
    /// v1: the turn ended, for this stop reason (ACP v1 prompt turn: the answer ends the turn).
    Ended(String),
}

/// `initialize`: the daemon's `<name> <version>`, `None` when it did not answer.
pub(crate) fn initialize(
    client: &mut Client,
    within: Duration,
) -> Result<Option<String>, WireError> {
    if client.version() == Version::V1 {
        return v1::initialize(client, within);
    }
    let info = Implementation::new(NAME, env!("CARGO_PKG_VERSION"));
    // The extension advertised, so the daemon sends the `_ai.localix/*` notifications the run waits
    // for (`_ai.localix/sessions/pending`): `ai.localix/protocol` (site/content/docs/protocol.md "The
    // extension").
    let capabilities = ClientCapabilities::new().meta(advertisement());
    let initialize = InitializeRequest::new(ProtocolVersion::V2, info).capabilities(capabilities);
    let answer = client.call::<InitializeRequest>(&initialize, within)?;
    Ok(answer.map(|answer| format!("{} {}", answer.info.name, answer.info.version)))
}

/// `session/new` in `work`, with `meta`.
pub(crate) fn new_session(
    client: &mut Client,
    work: &Path,
    meta: Meta,
    within: Duration,
) -> Result<Option<Opened>, WireError> {
    if client.version() == Version::V1 {
        return v1::new_session(client, work, meta, within);
    }
    let new = NewSessionRequest::new(work.to_path_buf()).meta(meta);
    let answer = client.call::<NewSessionRequest>(&new, within)?;
    Ok(answer.map(|session| Opened {
        id: session.session_id.to_string(),
        choices: choices(&session.config_options),
    }))
}

/// Sets the select option `option` of session `id` to `value`: the options after, as answered.
pub(crate) fn set(
    client: &mut Client,
    id: &str,
    option: &str,
    value: &str,
    within: Duration,
) -> Result<Option<Vec<Choice>>, WireError> {
    if client.version() == Version::V1 {
        return v1::set(client, id, option, value, within);
    }
    let value = SessionConfigOptionValue::id(value.to_owned());
    let set = SetSessionConfigOptionRequest::new(id.to_owned(), option.to_owned(), value);
    let answer = client.call::<SetSessionConfigOptionRequest>(&set, within)?;
    Ok(answer.map(|answer| choices(&answer.config_options)))
}

/// A prompt of one text to session `id`.
pub(crate) fn prompt(
    client: &mut Client,
    id: &str,
    text: &str,
    within: Duration,
) -> Result<Prompted, WireError> {
    if client.version() == Version::V1 {
        return v1::prompt(client, id, text, within);
    }
    let request = PromptRequest::new(id.to_owned(), vec![ContentBlock::from(text)]);
    let answer = client.call::<PromptRequest>(&request, within)?;
    Ok(answer.map_or(Prompted::Refused, |_| Prompted::Inserted))
}

/// One page of `session/list`, of `cwd` when given, from `cursor` when given.
pub(crate) fn list_page(
    client: &mut Client,
    cwd: Option<PathBuf>,
    cursor: Option<String>,
    within: Duration,
) -> Result<Option<Page>, WireError> {
    if client.version() == Version::V1 {
        return v1::list_page(client, cwd, cursor, within);
    }
    let mut request = ListSessionsRequest::new();
    if let Some(cwd) = cwd {
        request = request.cwd(cwd);
    }
    if let Some(cursor) = cursor {
        request = request.cursor(cursor);
    }
    let answer = client.call::<ListSessionsRequest>(&request, within)?;
    Ok(answer.map(|page| Page {
        ids: page
            .sessions
            .iter()
            .map(|one| one.session_id.to_string())
            .collect(),
        next: page.next_cursor.map(|cursor| cursor.to_string()),
        meta: page.meta,
    }))
}

/// `session/close` of session `id`.
pub(crate) fn close(client: &mut Client, id: &str, within: Duration) -> Result<(), WireError> {
    if client.version() == Version::V1 {
        return v1::close(client, id, within);
    }
    let close = CloseSessionRequest::new(id.to_owned());
    client.call::<CloseSessionRequest>(&close, within).map(drop)
}

/// `session/resume` of session `id` in `work`, without a replay: whether it was answered.
pub(crate) fn resume(
    client: &mut Client,
    id: &str,
    work: &Path,
    within: Duration,
) -> Result<bool, WireError> {
    if client.version() == Version::V1 {
        return v1::resume(client, id, work, within);
    }
    let resume = ResumeSessionRequest::new(id.to_owned(), work.to_path_buf());
    Ok(client
        .call::<ResumeSessionRequest>(&resume, within)?
        .is_some())
}

/// v2's select options as the scenario reads them.
fn choices(options: &[SessionConfigOption]) -> Vec<Choice> {
    options
        .iter()
        .filter_map(|option| {
            let SessionConfigKind::Select(select) = &option.kind else {
                return None;
            };
            let mut values = Vec::new();
            if let SessionConfigSelectOptions::Ungrouped(flat) = &select.options {
                values.extend(flat.iter().map(|one| one.value.to_string()));
            }
            if let SessionConfigSelectOptions::Grouped(groups) = &select.options {
                let inner = groups.iter().flat_map(|group| group.options.iter());
                values.extend(inner.map(|one| one.value.to_string()));
            }
            Some(Choice {
                id: option.config_id.to_string(),
                category: category(option.category.as_ref()),
                values,
                current: select.current_value.to_string(),
            })
        })
        .collect()
}

/// A category as the wire writes it, from either version's typed value.
fn category(category: Option<&impl serde::Serialize>) -> Option<String> {
    let value = serde_json::to_value(category?).ok()?;
    value.as_str().map(ToOwned::to_owned)
}
