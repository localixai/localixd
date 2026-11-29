//! A session's folder as every harness will name it: `session/new`, `session/resume` and
//! `session/options` go on with the folder's real path, links resolved, once the machine says it
//! is a folder; a path with nothing there, or not a folder, is refused.

use std::path::{Path, PathBuf};

use localixd_contracts::acp::{
    AbsolutePath, Error, NewSessionRequest, ResumeSessionRequest, SessionOptionsRequest,
};
use serde_json::json;

use super::{Sessions, Wait, Waiting};
use crate::World;
use crate::io::{FolderRead, ReadCall};
use crate::machine::{self, Caller};

/// What goes on once the folder is read.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Then {
    New(Box<NewSessionRequest>),
    Resume(Box<ResumeSessionRequest>),
    Options(Box<SessionOptionsRequest>),
}

impl Then {
    fn cwd(&self) -> String {
        let cwd: &Path = match self {
            Self::New(request) => request.cwd.as_ref(),
            Self::Resume(request) => request.cwd.as_ref(),
            Self::Options(request) => request.cwd.as_ref(),
        };
        cwd.to_string_lossy().into_owned()
    }
}

impl Sessions {
    /// Asks the machine what the request's folder is, before anything else is done with it.
    pub(super) fn work_folder(world: &mut World, from: Caller, then: Then) {
        let cwd = then.cwd();
        let waiting = machine::Waiting::Sessions(Waiting(Wait::Folder {
            from,
            then: Box::new(then),
        }));
        world.read(ReadCall::Folder(cwd), waiting);
    }

    /// The folder was read: the request goes on with its real path, or is refused.
    pub(super) fn foldered(
        &mut self,
        world: &mut World,
        from: Caller,
        then: Then,
        read: FolderRead,
    ) {
        let given = then.cwd();
        let folder = match read {
            FolderRead::Real(path) => AbsolutePath::new(PathBuf::from(path)),
            FolderRead::Missing => {
                return refuse(world, from, &given, "no such folder on this machine");
            }
            FolderRead::NotAFolder => return refuse(world, from, &given, "not a folder"),
        };
        match then {
            Then::New(mut request) => {
                request.cwd = folder;
                Self::new_session(world, from, *request);
            }
            Then::Resume(mut request) => {
                request.cwd = folder;
                self.resume(world, from, &request);
            }
            Then::Options(mut request) => {
                request.cwd = folder;
                self.options_of(world, from, &request);
            }
        }
    }
}

fn refuse(world: &mut World, from: Caller, cwd: &str, reason: &str) {
    let error = Error::invalid_params().data(json!({ "cwd": cwd, "reason": reason }));
    world.answer(from.conn, from.req, Err(error));
}
