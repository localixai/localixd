//! This machine's links as the access tests place them: a folder read is answered by its real
//! path, each link it passes through followed.

use localixd_core::FolderRead;

/// The links placed, each `from` pointing to `to`.
#[derive(Debug, Default)]
pub(crate) struct Links(Vec<(String, String)>);

impl Links {
    /// Places a link at `from` that points to `to`: a folder under it is read as under `to`.
    pub(crate) fn place(&mut self, from: &str, to: &str) {
        self.0.push((from.to_owned(), to.to_owned()));
    }

    /// What this machine says a folder is: its real path, links followed.
    pub(crate) fn real(&self, path: &str) -> FolderRead {
        let through = self.0.iter().find_map(|(from, to)| {
            let rest = path.strip_prefix(from.as_str())?;
            (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
        });
        FolderRead::Real(through.unwrap_or_else(|| path.to_owned()))
    }
}
