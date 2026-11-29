//! The live scenario's calls in stable ACP v1 (`live --acp 1`), each from the SDK's typed `v1`
//! values (`agent-client-protocol-schema` 1.22.0): `initialize` asking 1 (ACP v1
//! initialization), `session/new`, `session/resume` and `session/close` (v1 session setup),
//! `session/set_config_option` with a select's bare value (v1 session config options),
//! `session/prompt` whose answer `{stopReason}` ends the turn (v1 prompt turn) and
//! `session/list` (v1 session list). The method names are the SDK's v1 table's.

use super::{Choice, Opened, Page, Prompted};
use crate::acp_v1::{
    self, AGENT_METHOD_NAMES, ClientCapabilities, CloseSessionRequest, CloseSessionResponse,
    Implementation, InitializeRequest, InitializeResponse, ListSessionsRequest,
    ListSessionsResponse, Meta, NewSessionRequest, NewSessionResponse, PromptRequest,
    PromptResponse, ResumeSessionRequest, ResumeSessionResponse, SessionConfigKind,
    SessionConfigOption, SessionConfigSelectOptions, SetSessionConfigOptionRequest,
    SetSessionConfigOptionResponse,
};
use crate::live::client::Client;
use crate::live::finding::FindingKind;
use crate::live::wire::{Rpc, WireError};
use localixd_contracts::ProtocolVersion;
use localixd_contracts::meta::advertisement;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Each v1 request type the scenario sends, with its name from the SDK's v1 table.
macro_rules! v1_calls {
    ($($request:ty => $answer:ty = $name:ident;)*) => {
        $(
            impl Rpc for $request {
                const METHOD: &'static str = AGENT_METHOD_NAMES.$name;
                type Params = Self;
                type Answer = $answer;
            }
        )*
    };
}

v1_calls! {
    InitializeRequest => InitializeResponse = initialize;
    NewSessionRequest => NewSessionResponse = session_new;
    SetSessionConfigOptionRequest => SetSessionConfigOptionResponse = session_set_config_option;
    PromptRequest => PromptResponse = session_prompt;
    ListSessionsRequest => ListSessionsResponse = session_list;
    CloseSessionRequest => CloseSessionResponse = session_close;
    ResumeSessionRequest => ResumeSessionResponse = session_resume;
}

/// `initialize` asking version 1: the daemon's `<name> <version>` from `agentInfo`; an answer of
/// another version is a finding (v1 initialization, "Version negotiation").
pub(super) fn initialize(
    client: &mut Client,
    within: Duration,
) -> Result<Option<String>, WireError> {
    let info = Implementation::new(super::NAME, env!("CARGO_PKG_VERSION"));
    // The extension advertised where v1 puts it, `clientCapabilities._meta`.
    let capabilities = ClientCapabilities::new().meta(advertisement());
    let request = InitializeRequest::new(ProtocolVersion::V1)
        .client_capabilities(capabilities)
        .client_info(info);
    let Some(answer) = client.call::<InitializeRequest>(&request, within)? else {
        return Ok(None);
    };
    if answer.protocol_version != ProtocolVersion::V1 {
        let detail = format!("asked 1, answered {}", answer.protocol_version);
        client.findings().add(FindingKind::Scenario, detail, None);
    }
    let named = answer.agent_info.map_or_else(
        || "unnamed".to_owned(),
        |info| format!("{} {}", info.name, info.version),
    );
    Ok(Some(named))
}

/// `session/new` in `work`, with `meta`, no MCP server.
pub(super) fn new_session(
    client: &mut Client,
    work: &Path,
    meta: Meta,
    within: Duration,
) -> Result<Option<Opened>, WireError> {
    let new = NewSessionRequest::new(work.to_path_buf()).meta(meta);
    let answer = client.call::<NewSessionRequest>(&new, within)?;
    Ok(answer.map(|session| Opened {
        id: session.session_id.to_string(),
        choices: choices(session.config_options.as_deref().unwrap_or_default()),
    }))
}

/// A select option set by its bare value (v1 has no `type` for a select's value).
pub(super) fn set(
    client: &mut Client,
    id: &str,
    option: &str,
    value: &str,
    within: Duration,
) -> Result<Option<Vec<Choice>>, WireError> {
    let set = SetSessionConfigOptionRequest::new(id.to_owned(), option.to_owned(), value);
    let answer = client.call::<SetSessionConfigOptionRequest>(&set, within)?;
    Ok(answer.map(|answer| choices(&answer.config_options)))
}

/// A prompt: its answer ends the turn, with the stop reason as the wire writes it.
pub(super) fn prompt(
    client: &mut Client,
    id: &str,
    text: &str,
    within: Duration,
) -> Result<Prompted, WireError> {
    let request = PromptRequest::new(id.to_owned(), vec![acp_v1::ContentBlock::from(text)]);
    let Some(answer) = client.call::<PromptRequest>(&request, within)? else {
        return Ok(Prompted::Refused);
    };
    let reason = serde_json::to_value(answer.stop_reason)?;
    Ok(Prompted::Ended(
        reason.as_str().unwrap_or_default().to_owned(),
    ))
}

/// One page of `session/list`.
pub(super) fn list_page(
    client: &mut Client,
    cwd: Option<PathBuf>,
    cursor: Option<String>,
    within: Duration,
) -> Result<Option<Page>, WireError> {
    let request = ListSessionsRequest::new().cwd(cwd).cursor(cursor);
    let answer = client.call::<ListSessionsRequest>(&request, within)?;
    Ok(answer.map(|page| Page {
        ids: page
            .sessions
            .iter()
            .map(|one| one.session_id.to_string())
            .collect(),
        next: page.next_cursor,
        meta: page.meta,
    }))
}

/// `session/close`.
pub(super) fn close(client: &mut Client, id: &str, within: Duration) -> Result<(), WireError> {
    let close = CloseSessionRequest::new(id.to_owned());
    client.call::<CloseSessionRequest>(&close, within).map(drop)
}

/// `session/resume`, which in v1 replays nothing (v1 session setup, "Resuming sessions").
pub(super) fn resume(
    client: &mut Client,
    id: &str,
    work: &Path,
    within: Duration,
) -> Result<bool, WireError> {
    let resume = ResumeSessionRequest::new(id.to_owned(), work.to_path_buf());
    Ok(client
        .call::<ResumeSessionRequest>(&resume, within)?
        .is_some())
}

/// v1's select options as the scenario reads them.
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
                id: option.id.to_string(),
                category: super::category(option.category.as_ref()),
                values,
                current: select.current_value.to_string(),
            })
        })
        .collect()
}
