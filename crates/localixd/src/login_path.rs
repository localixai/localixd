//! The login shell's `PATH`, read once when a detached `serve` boots. Harnesses are found on the
//! daemon's `PATH` and start with it (S3's base set), and the `PATH` of an editor started from the
//! Dock is the system's short one, without the version managers' folders a terminal has. So the
//! person's login shell is asked for its own (`$SHELL -lc 'printf %s "$PATH"'`, literal arguments,
//! one deadline, its output bounded) and its folders the daemon lacks are added after its own. A
//! shell that fails, is late or prints no path changes nothing, said in the log.

use std::collections::BTreeMap;
use std::time::Duration;

use localixd_core::{Level, Log};
use localixd_process::{Ended, Exit, Program, Run};

use crate::log::Logger;

/// How long the login shell may take: a shell that loads slowly is not waited for longer.
const SHELL_WITHIN: Duration = Duration::from_secs(3);

/// The most of the shell's output read: a `PATH` with a banner before it.
const SHELL_OUTPUT_BYTES: usize = 64 * 1024;

/// Adds the login shell's `PATH` folders that `env`'s `PATH` lacks, after its own.
pub async fn widen(env: &mut BTreeMap<String, String>, log: Logger) {
    let shell = env
        .get("SHELL")
        .filter(|shell| shell.starts_with('/'))
        .map_or("/bin/sh", String::as_str)
        .to_owned();
    let run = Run::new(
        Program::new(&shell)
            .args(["-lc", "printf %s \"$PATH\""])
            .env(env.iter()),
    )
    .limit(SHELL_OUTPUT_BYTES)
    .deadline(SHELL_WITHIN);
    let said = match localixd_process::run(&run).await {
        Ok(output) if output.ended == Ended::Exit(Exit::Code(0)) && !output.cut => {
            parse(&String::from_utf8_lossy(&output.stdout))
        }
        Ok(output) => {
            let why = Log::new(Level::Warn, "path.shell_failed")
                .with("shell", &shell)
                .with("ended", format!("{:?}", output.ended));
            log.write(&why);
            return;
        }
        Err(error) => {
            log.write(&Log::new(Level::Warn, "path.shell_failed").with("error", error));
            return;
        }
    };
    let Some(shell_path) = said else {
        log.write(&Log::new(Level::Warn, "path.shell_unread").with("shell", &shell));
        return;
    };
    let own = env.get("PATH").map_or("", String::as_str);
    let merged = merge(own, &shell_path);
    let before = own.split(':').filter(|dir| !dir.is_empty()).count();
    let added = merged.split(':').count().saturating_sub(before);
    log.write(&Log::new(Level::Info, "path.widened").with("added", added));
    env.insert("PATH".to_owned(), merged);
}

/// The `PATH` the shell printed: its output's last line (a login banner may come first), when it
/// names a folder.
fn parse(stdout: &str) -> Option<String> {
    let last = stdout.lines().last()?.trim();
    (last.contains('/') && !last.contains('\0')).then(|| last.to_owned())
}

/// `own`'s folders first, then those of `shell` it lacks, each once.
fn merge(own: &str, shell: &str) -> String {
    let mut dirs: Vec<&str> = Vec::with_capacity(32);
    for dir in own.split(':').chain(shell.split(':')) {
        if !dir.is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs.join(":")
}

#[cfg(test)]
mod tests {
    use super::{merge, parse};

    #[test]
    fn the_last_line_is_the_path_and_a_banner_before_it_is_left() {
        assert_eq!(
            parse("Welcome!\n/a/bin:/usr/bin").as_deref(),
            Some("/a/bin:/usr/bin")
        );
        assert_eq!(parse("no path here"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn own_folders_come_first_and_the_shells_are_added_once() {
        assert_eq!(
            merge("/usr/bin:/bin", "/opt/n/bin:/usr/bin:/opt/n/bin"),
            "/usr/bin:/bin:/opt/n/bin"
        );
        assert_eq!(merge("", "/x"), "/x");
    }
}
