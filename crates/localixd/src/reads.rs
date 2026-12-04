//! The core's reads of this machine ([`ReadCall`]), each off the async threads and on a task of
//! its own, so a folder that never answers (one behind a macOS permission prompt) holds only the
//! request that named it; the answer comes back as mail.

use std::path::Path;
use std::sync::Arc;

use localixd_contracts::frame::AskId;
use localixd_core::{FilesFailure, FolderRead, Input, Print, ReadAnswer, ReadCall};
use localixd_files::bounded::READ_DEADLINE;

use crate::adapters::Mailbox;
use crate::catalog::Catalog;
use crate::files::FilesLink;
use crate::shell::Mail;

/// Reads what `call` asks and mails the core the answer; a files call is carried out with the
/// search listings of `files` (`crate::files`), a check of the harnesses with `catalog`.
pub async fn read(
    mailbox: Mailbox,
    files: Option<FilesLink>,
    catalog: Option<Arc<Catalog>>,
    ask: AskId,
    call: ReadCall,
) {
    let answer = match call {
        ReadCall::Folder(path) => {
            let read = tokio::task::spawn_blocking(move || folder(Path::new(&path))).await;
            // A read that panicked tells the request nothing is there, never hangs it.
            ReadAnswer::Folder(read.unwrap_or(FolderRead::Missing))
        }
        ReadCall::Print(path) => {
            let read = localixd_fs::bounded(READ_DEADLINE, move || {
                localixd_fs::session::print(Path::new(&path))
            })
            .await;
            // A file that cannot be read now, or late, is not known unchanged: no print, so the
            // core replays the session from its harness rather than serve what it kept.
            ReadAnswer::Print(read.ok().flatten().map(|print| Print {
                dev: print.identity.dev,
                ino: print.identity.ino,
                size: print.identity.size,
                tail: print.tail,
            }))
        }
        ReadCall::Files(call) => ReadAnswer::Files(match &files {
            Some(files) => crate::files::carry(files, *call).await,
            // Only before `Adapters::serve_git`: a search must never run git with nothing set.
            None => Err(FilesFailure::Failed(
                "the daemon's files are not set up".to_owned(),
            )),
        }),
        ReadCall::Machine => match crate::machine::facts().await {
            Some(facts) => ReadAnswer::Machine(Box::new(facts)),
            // No name could be made, which the plain names always are (`machine::name`).
            None => return,
        },
        ReadCall::Harnesses { network } => {
            ReadAnswer::Harnesses(crate::catalog::check(catalog, network, &mailbox).await)
        }
        ReadCall::HarnessChange(change) => {
            ReadAnswer::HarnessChanged(crate::manage::change(catalog, change, &mailbox).await)
        }
        ReadCall::RegistryAgents => {
            ReadAnswer::RegistryAgents(crate::manage::agents(catalog).await)
        }
        ReadCall::Ask(ask) => ReadAnswer::Asked(crate::asks::ask(*ask).await),
    };
    drop(mailbox.send(Mail::Input(Input::Read(ask, answer))).await);
}

/// What is at `path`: a folder by its real path, links followed, or why not.
fn folder(path: &Path) -> FolderRead {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => localixd_fs::view::real(path).map_or_else(
            || FolderRead::Real(path.to_string_lossy().into_owned()),
            |real| FolderRead::Real(real.to_string_lossy().into_owned()),
        ),
        Ok(_) => FolderRead::NotAFolder,
        Err(_) => FolderRead::Missing,
    }
}
