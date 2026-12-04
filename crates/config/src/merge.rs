//! The harnesses of the three sources merged: the installed ones, then those found on this
//! machine, then the person's entries, by id and in that order. The daemon has none of its own
//! (D1): every harness is one of these.

use localixd_contracts::ext::harnesses::HarnessSource;
use localixd_contracts::ids::HarnessId;
use localixd_harness::definition::{HarnessDefinition, Icon};

use crate::error::MergeError;
use crate::harnesses::{Entry, UserConfig};
use crate::icon::check_icon;

/// A definition and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sourced {
    /// How to run it.
    pub definition: HarnessDefinition,
    /// Where it came from (an `extends` keeps its base's).
    pub source: HarnessSource,
    /// Whether `_ai.localix/harnesses/remove` takes it away: one added from the registry (an
    /// `extends` of its own id keeps that), or a whole definition of `harnesses.toml`. A found
    /// agent, or a change under an id of its own, is not.
    pub removable: bool,
}

/// The three sources, in the order they give way: a found agent never replaces an installed one.
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    /// The person's `harnesses.toml`.
    pub config: &'a UserConfig,
    /// `harnesses.installed.json`.
    pub installed: &'a [HarnessDefinition],
    /// The agents found on this machine.
    pub detected: &'a [HarnessDefinition],
}

/// An icon an entry gives, which must be a plain drawing: it is the person's (or an installed
/// harness's), so a bad one is said rather than dropped.
fn checked(id: &HarnessId, icon: Option<&Icon>) -> Result<(), MergeError> {
    icon.map_or(Ok(()), |icon| {
        check_icon(icon.as_str()).map_err(|problem| MergeError::Icon {
            id: id.clone(),
            problem,
        })
    })
}

/// A found harness's icon, kept only when it is a plain drawing (S5). It came from the registry,
/// not from the person, so a bad one costs the icon, not the daemon's start.
fn safe_icon(mut definition: HarnessDefinition) -> HarnessDefinition {
    if definition
        .icon
        .as_ref()
        .is_some_and(|icon| check_icon(icon.as_str()).is_err())
    {
        definition.icon = None;
    }
    definition
}

/// The merged list, in the order a JavaScript `Map` keeps: a replaced id keeps its place, a
/// removed one leaves it, a new one goes last. The lists are a few dozen at most, so a lookup is
/// a scan.
#[derive(Default)]
struct ById(Vec<Sourced>);

impl ById {
    fn at(&self, id: &HarnessId) -> Option<usize> {
        self.0.iter().position(|each| &each.definition.id == id)
    }

    fn set(&mut self, sourced: Sourced) {
        match self.at(&sourced.definition.id) {
            Some(at) => {
                if let Some(slot) = self.0.get_mut(at) {
                    *slot = sourced;
                }
            }
            None => self.0.push(sourced),
        }
    }
}

/// Every harness of the three sources, merged. A found harness never replaces an installed one of
/// the same id, nor one an installed harness `covers`. The person's entries come last, so one can
/// `extends` or hide any harness the person has, or another entry; an `extends` keeps its
/// base's source. An entry that changes itself (`id` and `extends` the same) while that harness
/// is not here is passed over: a found agent that was uninstalled must not stop the daemon.
///
/// # Errors
/// [`MergeError::Icon`] for an installed harness's or an entry's icon that is not a plain
/// drawing, [`MergeError::ExtendsUnknown`] for an entry that extends an id no source gives.
pub fn merge_sourced(sources: Sources<'_>) -> Result<Vec<Sourced>, MergeError> {
    let mut by_id = ById(Vec::with_capacity(
        sources.installed.len() + sources.detected.len(),
    ));
    for definition in sources.installed {
        // One id once: the file is written so, and the first of a hand-edited twin is kept.
        if by_id.at(&definition.id).is_some() {
            continue;
        }
        checked(&definition.id, definition.icon.as_ref())?;
        by_id.set(Sourced {
            definition: definition.clone(),
            source: HarnessSource::Installed,
            removable: true,
        });
    }
    // A found agent an installed harness already stands for is that harness.
    let covered: Vec<HarnessId> = by_id
        .0
        .iter()
        .flat_map(|each| each.definition.covers.iter().flatten().cloned())
        .collect();
    for definition in sources.detected {
        if by_id.at(&definition.id).is_none() && !covered.contains(&definition.id) {
            by_id.set(Sourced {
                definition: safe_icon(definition.clone()),
                source: HarnessSource::Detected,
                removable: false,
            });
        }
    }
    for entry in sources.config.entries() {
        apply(&mut by_id, entry)?;
    }
    Ok(by_id.0)
}

fn apply(by_id: &mut ById, entry: &Entry) -> Result<(), MergeError> {
    match entry {
        Entry::Disabled(id) => {
            if let Some(at) = by_id.at(id) {
                by_id.0.remove(at);
            }
        }
        Entry::Define(definition) => {
            checked(&definition.id, definition.icon.as_ref())?;
            by_id.set(Sourced {
                definition: (**definition).clone(),
                source: HarnessSource::Config,
                removable: true,
            });
        }
        Entry::Change(change) => {
            checked(&change.id, change.icon.as_ref())?;
            let base = by_id.at(&change.extends).and_then(|at| by_id.0.get(at));
            let Some(base) = base else {
                if change.extends == change.id {
                    return Ok(());
                }
                return Err(MergeError::ExtendsUnknown {
                    id: change.id.clone(),
                    base: change.extends.clone(),
                });
            };
            let sourced = Sourced {
                definition: change.applied_to(&base.definition),
                source: base.source,
                removable: base.removable && change.id == change.extends,
            };
            by_id.set(sourced);
        }
    }
    Ok(())
}

/// The merged definitions alone, for callers that need no source.
///
/// # Errors
/// As [`merge_sourced`].
pub fn merge_definitions(sources: Sources<'_>) -> Result<Vec<HarnessDefinition>, MergeError> {
    Ok(merge_sourced(sources)?
        .into_iter()
        .map(|sourced| sourced.definition)
        .collect())
}
