//! `localixd harnesses [--json]`: the harnesses this machine has and whether each can run, as
//! `boot` resolves them, printed a line each (the default marked `*`), or the list as JSON
//! indented by two, icons left out.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::process::ExitCode;

use localixd_config::resolve::{HarnessState, ResolvedHarness};
use localixd_contracts::ext::harnesses::HarnessSource;
use localixd_harness::definition::Description;
use serde::Serialize;

use crate::boot::{self, BootError, Harnesses};

/// A harness as `--json` prints it: its info but the icon, its state, its source.
#[derive(Serialize)]
struct Listed<'a> {
    id: &'a str,
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
    state: &'a HarnessState,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<HarnessSource>,
}

/// Why the list could not be printed.
#[derive(Debug, thiserror::Error)]
enum ListError {
    #[error(transparent)]
    Boot(#[from] BootError),
    #[error("the list as JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the runtime: {0}")]
    Runtime(#[source] std::io::Error),
}

/// Runs `localixd harnesses`; its exit code (0, or 1 with the reason on stderr).
pub fn run(json: bool) -> ExitCode {
    let printed = resolved().and_then(|harnesses| {
        if json {
            as_json(&harnesses.resolved).map_err(ListError::from)
        } else {
            Ok(as_lines(&harnesses))
        }
    });
    match printed {
        Ok(text) => {
            // A reader that stopped early (`| head`) is not a failure of the command.
            drop(std::io::stdout().write_all(text.as_bytes()));
            ExitCode::SUCCESS
        }
        Err(error) => failed(&error),
    }
}

/// The harnesses `boot` resolves for this daemon's folder, on a runtime of their own.
fn resolved() -> Result<Harnesses, ListError> {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(ListError::Runtime)?;
    let home = boot::home(&env)?;
    Ok(runtime.block_on(boot::harnesses(&home, &env))?)
}

/// Says why a command failed (`localixd: <why>`), with exit 1.
pub(crate) fn failed(error: &dyn std::fmt::Display) -> ExitCode {
    // Nothing more can be said when stderr is gone; the exit code still says it.
    drop(writeln!(std::io::stderr(), "localixd: {error}"));
    ExitCode::from(1)
}

fn as_json(harnesses: &[ResolvedHarness]) -> Result<String, serde_json::Error> {
    let listed: Vec<Listed<'_>> = harnesses
        .iter()
        .map(|harness| Listed {
            id: harness.info.id.as_str(),
            name: harness.info.name.as_str(),
            description: harness.info.description.as_ref().map(Description::as_str),
            state: &harness.state,
            source: harness.source,
        })
        .collect();
    Ok(serde_json::to_string_pretty(&listed)? + "\n")
}

fn as_lines(harnesses: &Harnesses) -> String {
    let marked = harnesses
        .default_harness
        .as_ref()
        .or_else(|| harnesses.resolved.first().map(|first| &first.info.id));
    let mut lines = Vec::with_capacity(harnesses.resolved.len());
    for harness in &harnesses.resolved {
        let mark = if Some(&harness.info.id) == marked {
            '*'
        } else {
            ' '
        };
        let found = if harness.source == Some(HarnessSource::Detected) {
            " (found on this machine)"
        } else {
            ""
        };
        let id = pad_end(harness.info.id.as_str(), 16);
        let name = pad_end(harness.info.name.as_str(), 20);
        let state = state_text(&harness.state);
        lines.push(format!("{mark} {id} {name} {state}{found}\n"));
    }
    lines.concat()
}

/// What a state says beside a harness's name.
pub(crate) fn state_text(state: &HarnessState) -> String {
    match state {
        HarnessState::Ready => "ready".to_owned(),
        HarnessState::Missing { command } => format!("needs {command}"),
        HarnessState::Outdated {
            command,
            found,
            tested,
        } => format!(
            "{command} {} is older than {}",
            found.as_str(),
            tested.as_str()
        ),
        HarnessState::Unsupported { protocol } => format!("speaks ACP v{protocol}, not v1 or v2"),
    }
}

/// `text` padded with spaces to `width`, counted in UTF-16 code units as JavaScript's `padEnd`
/// counts: the listing's columns are held to that width, a name outside the Basic Multilingual
/// Plane included.
fn pad_end(text: &str, width: usize) -> String {
    let short = width.saturating_sub(text.encode_utf16().count());
    let mut padded = String::with_capacity(text.len().saturating_add(short));
    padded.push_str(text);
    padded.extend(std::iter::repeat_n(' ', short));
    padded
}

#[cfg(test)]
mod tests {
    use super::pad_end;

    #[test]
    fn padding_counts_as_javascript_does() {
        assert_eq!(pad_end("fake", 6), "fake  ");
        assert_eq!(
            pad_end("a-very-long-harness-id", 6),
            "a-very-long-harness-id"
        );
        // One astral character is two UTF-16 units, as `padEnd` counts it.
        assert_eq!(pad_end("\u{1F600}", 4), "\u{1F600}  ");
    }
}
