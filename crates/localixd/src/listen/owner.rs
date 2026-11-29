//! The owner's token, the file `token`: who presents it over TCP is `local`. A file that reads with
//! text is the token, used unchanged; one missing, empty or unreadable is made anew, `lxo_` and 32
//! random bytes, written whole at 0600. A present file another user may read (mode wider than 0600)
//! is narrowed to 0600 when read, said in one warning naming its old mode; one this user cannot
//! narrow (not its owner) is refused.

use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use localixd_core::{Level, Log};

use super::{gate, random_text};
use crate::log::Logger;

/// The bits of a mode that let another user in.
const OTHERS: u32 = 0o077;

/// The token's text when the file holds one, its mode narrowed first.
fn read(path: &Path, log: Logger) -> Result<Option<String>, String> {
    let Ok(mut file) = std::fs::File::open(path) else {
        return Ok(None);
    };
    let mut text = String::new();
    if file.read_to_string(&mut text).is_err() || text.trim().is_empty() {
        return Ok(None);
    }
    // The open file itself is narrowed, so a file swapped in after the read is never touched.
    let mode = file
        .metadata()
        .map_err(|error| format!("{}: {error}", path.display()))?
        .permissions()
        .mode()
        & 0o777;
    if mode & OTHERS != 0 {
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|error| {
                format!(
                    "{} may be read by other users (mode {mode:04o}) and cannot be narrowed to \
                     0600: {error}; make it this user's, or remove it to have a new one made",
                    path.display()
                )
            })?;
        let said = Log::new(Level::Warn, "token.narrowed")
            .with("path", path.display())
            .with("mode", format!("{mode:04o}"));
        log.write(&said);
    }
    Ok(Some(text.trim().to_owned()))
}

/// The owner's token by its SHA-256 in hex, made when missing.
///
/// # Errors
/// A file that cannot be narrowed or written, or no randomness.
pub fn owner_token(home: &Path, log: Logger) -> Result<String, String> {
    let path = home.join("token");
    if let Some(token) = read(&path, log)? {
        return Ok(gate::token_hash(&token));
    }
    let made = format!("lxo_{}", random_text().ok_or("no randomness for a token")?);
    localixd_fs::builds::replace_private(&path, format!("{made}\n").as_bytes())
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(gate::token_hash(&made))
}
