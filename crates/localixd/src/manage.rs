//! A client's change of the harnesses (`_ai.localix/harnesses/add`, `harnesses/remove`) and the
//! registry's agents (`harnesses/available`), made as `localixd harness` makes them (`added`), or
//! in `harnesses.toml` for a harness added by its command (`defined`). A registry add's step is
//! told to every client as the warm-up's are (`harnesses/preparing`); the core then checks the
//! machine again, which finds what was added or taken away.

use std::sync::Arc;

use localixd_contracts::ext::harnesses::PreparingKind;
use localixd_contracts::ext::manage::RegistryAgent;
use localixd_core::{ChangeFailure, HarnessChange};

use crate::adapters::Mailbox;
use crate::added::{self, AddError};
use crate::catalog::Catalog;
use crate::defined;
use crate::install::Limits;
use crate::progress::Progress;
use crate::warm::report::Report;

/// Makes `change`: what the person should know of it, a line each; or why it was not made.
///
/// # Errors
/// [`ChangeFailure::Refused`] when it may not be made as asked, [`ChangeFailure::Failed`] when it
/// was tried and failed.
pub async fn change(
    catalog: Option<Arc<Catalog>>,
    change: HarnessChange,
    mailbox: &Mailbox,
) -> Result<Vec<String>, ChangeFailure> {
    let Some(catalog) = catalog else {
        return Err(ChangeFailure::Failed(
            "the daemon's harnesses are not set up".to_owned(),
        ));
    };
    match change {
        HarnessChange::Add { id, force } => {
            let mut report = Report::new(Some(mailbox));
            let at = report.add(PreparingKind::Install, Some(id.clone()), None, None);
            report.run(at).await;
            let (home, env) = (catalog.home(), catalog.env());
            let none = Progress::none();
            let added = added::add(home, id.as_str(), force, env, Limits::default(), &none).await;
            let ended = added.as_ref().map(|_| ()).map_err(ToString::to_string);
            report.end(at, ended).await;
            report.finish().await;
            added.map(|added| added.notes).map_err(failure)
        }
        HarnessChange::Define { id, command, force } => {
            defined::define(catalog.home(), catalog.env(), &id, &command, force).await
        }
        HarnessChange::Remove { id } => {
            let home = catalog.home().to_owned();
            let removed = tokio::task::spawn_blocking(move || defined::remove(&home, &id)).await;
            match removed {
                Ok(removed) => removed.map(|()| Vec::new()),
                Err(panicked) => Err(ChangeFailure::Failed(panicked.to_string())),
            }
        }
    }
}

/// Every agent the registry lists, as a client reads it; or why the registry could not be read.
///
/// # Errors
/// Why not, in words.
pub async fn agents(catalog: Option<Arc<Catalog>>) -> Result<Vec<RegistryAgent>, String> {
    let Some(catalog) = catalog else {
        return Err("the daemon's harnesses are not set up".to_owned());
    };
    added::registry_agents(catalog.home(), catalog.env())
        .await
        .map_err(|error| error.to_string())
}

/// An add or a remove that failed, as the core reads it: refused as asked, or failed trying.
pub(crate) fn failure(error: AddError) -> ChangeFailure {
    match error {
        AddError::Refused(why) => ChangeFailure::Refused(why),
        AddError::Failed(why) => ChangeFailure::Failed(why),
        error @ (AddError::Boot(_)
        | AddError::Registry(_)
        | AddError::Install(_)
        | AddError::Installed { .. }
        | AddError::Runtime(_)) => ChangeFailure::Failed(error.to_string()),
    }
}
