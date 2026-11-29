//! The session's options as the live scenario sets them: the model by the value asked (a select
//! of category `model`, whose options may be grouped) and the thought level by its first, lowest
//! value (category `thought_level`), each read from the options the daemon answered in the
//! version the run speaks ([`Choice`]).

use super::HarnessSpec;
use super::client::Client;
use super::finding::{FindingKind, Step};
use super::report::HarnessRun;
use super::scenario::timed;
use super::speak::{self, Choice};
use super::wire::WireError;
use std::time::Duration;

/// Sets the model option (category `model`, a select whose options may be grouped) to the value
/// asked, when the session offers it.
pub(super) fn set_model(
    client: &mut Client,
    id: &str,
    options: &[Choice],
    spec: &HarnessSpec,
    run: &mut HarnessRun,
    within: Duration,
) -> Result<(), WireError> {
    client.findings().at(Step::SetModel);
    let Some(option) = select(options, "model") else {
        let detail = "the session offers no model option (category model, a select)".to_owned();
        client.findings().add(FindingKind::Scenario, detail, None);
        return Ok(());
    };
    let wanted = spec.model.to_string();
    if !option.values.contains(&wanted) {
        let detail = format!(
            "model {wanted} is not offered; offered: {}",
            option.values.join(", ")
        );
        client.findings().add(FindingKind::Scenario, detail, None);
        return Ok(());
    }
    let (took, answer) = timed(|| speak::set(client, id, &option.id, &wanted, within))?;
    run.timings.set_model_ms = Some(took);
    let current = answer.and_then(|after| current(&after, &option.id));
    if current.as_ref() != Some(&wanted) {
        let detail = format!("after the set the model reads {current:?}, not {wanted}");
        client.findings().add(FindingKind::Scenario, detail, None);
    }
    run.model_set = current;
    Ok(())
}

/// Sets the thought level (category `thought_level`) to its first, lowest value, when there is one.
pub(super) fn set_thought(
    client: &mut Client,
    id: &str,
    options: &[Choice],
    run: &mut HarnessRun,
    within: Duration,
) -> Result<(), WireError> {
    client.findings().at(Step::SetThought);
    let Some(option) = select(options, "thought_level") else {
        return Ok(());
    };
    let Some(lowest) = option.values.first() else {
        return Ok(());
    };
    if speak::set(client, id, &option.id, lowest, within)?.is_some() {
        run.thought_level = Some(lowest.clone());
    }
    Ok(())
}

/// The first select option of `category`.
fn select<'a>(options: &'a [Choice], category: &str) -> Option<&'a Choice> {
    options
        .iter()
        .find(|option| option.category.as_deref() == Some(category))
}

/// The current value of the select option `id`.
fn current(options: &[Choice], id: &str) -> Option<String> {
    let option = options.iter().find(|option| option.id == id)?;
    Some(option.current.clone())
}
