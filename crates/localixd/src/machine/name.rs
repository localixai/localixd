//! The machine's name as a person would say it: the one its person gave it, else the host name's
//! first label, else what the system is called plainly; tidied to one line. The ladder runs over
//! what the shell read, so each rung is tested without the machine.

use localixd_contracts::ext::machine::MachineName;
use unicode_segmentation::UnicodeSegmentation;

/// The longest machine name the daemon gives a service; a longer one is cut.
pub const MACHINE_NAME_MAX: usize = 60;

/// Where a system keeps the name its person gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Own {
    /// What a command prints (macOS: `scutil --get ComputerName`).
    Run(&'static [&'static str]),
    /// A file's `PRETTY_HOSTNAME` (Linux: `/etc/machine-info`, as `hostnamectl --pretty`).
    Read(&'static str),
    /// A variable of the environment (Windows: `COMPUTERNAME`).
    Env(&'static str),
}

/// Where `platform` (as Node names it) keeps its own name; `None` where it keeps none.
#[must_use]
pub fn own_source(platform: &str) -> Option<Own> {
    match platform {
        "darwin" => Some(Own::Run(&["scutil", "--get", "ComputerName"])),
        "linux" => Some(Own::Read("/etc/machine-info")),
        "win32" => Some(Own::Env("COMPUTERNAME")),
        _ => None,
    }
}

/// The name in what `source` answered: a command's output and a variable as they are, a file's
/// `PRETTY_HOSTNAME`.
#[must_use]
pub fn own_name(source: Own, answered: &str) -> Option<&str> {
    match source {
        Own::Run(_) | Own::Env(_) => Some(answered),
        Own::Read(_) => super::system::pretty_hostname(answered),
    }
}

/// What a system is called plainly, for a machine that gives no name of its own.
fn plain(platform: &str) -> &'static str {
    match platform {
        "darwin" => "Mac",
        "linux" => "Linux machine",
        "win32" => "Windows PC",
        _ => "Computer",
    }
}

/// The machine's name: `own` (what its own source said, `None` when it failed or took too long)
/// tidied, else the first label of `hostname` unless it is `localhost` (`Mac.fritz.box` is
/// `Mac`; never the DNS suffix a router handed out), else [`plain`]. `None` only if none of them
/// is a name, which the plain names always are.
#[must_use]
pub fn machine_name(platform: &str, own: Option<&str>, hostname: &str) -> Option<MachineName> {
    let label = hostname.split('.').next().unwrap_or_default();
    own.and_then(tidy_name)
        .or_else(|| tidy_name(label).filter(|label| label.as_str().to_lowercase() != "localhost"))
        .or_else(|| tidy_name(plain(platform)))
}

/// `text` on one line with single spaces, at most [`MACHINE_NAME_MAX`] of what a person sees as
/// one character (never cut inside one), and within as many `char`s as the wire's name holds;
/// `None` when nothing is left.
#[must_use]
pub fn tidy_name(text: &str) -> Option<MachineName> {
    let line = text
        .split(is_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut kept = String::with_capacity(line.len());
    let mut chars = 0_usize;
    for shown in line.graphemes(true).take(MACHINE_NAME_MAX) {
        chars = chars.saturating_add(shown.chars().count());
        if chars > MACHINE_NAME_MAX {
            break;
        }
        kept.push_str(shown);
    }
    MachineName::try_from(kept.trim_matches(is_space).to_owned()).ok()
}

/// Whether `c` is white space as JavaScript's `\s` reads it: Unicode's `White_Space` but U+0085,
/// and U+FEFF.
pub(super) fn is_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

#[cfg(test)]
mod tests {
    //! The name's ladder and its tidying, case by case; a machine is what the test hands the
    //! ladder.

    use super::*;

    /// The ladder on a machine whose own source answered `own` (as [`own_name`] reads it).
    fn named(platform: &str, own: Option<&str>, hostname: &str) -> String {
        let own = own.and_then(|text| own_name(own_source(platform)?, text));
        machine_name(platform, own, hostname).map_or_default(String::from)
    }

    const HOST: &str = "Mac.fritz.box";

    #[test]
    fn macos_the_computer_name_asked_of_scutil() {
        assert_eq!(
            named("darwin", Some("okak’s MacBook Pro\n"), HOST),
            "okak’s MacBook Pro"
        );
        assert_eq!(
            own_source("darwin"),
            Some(Own::Run(&["scutil", "--get", "ComputerName"]))
        );
    }

    #[test]
    fn linux_the_pretty_hostname_quoted_or_not() {
        assert_eq!(own_source("linux"), Some(Own::Read("/etc/machine-info")));
        let file = |text| named("linux", Some(text), HOST);
        assert_eq!(
            file("PRETTY_HOSTNAME=\"Build box\"\nCHASSIS=server\n"),
            "Build box"
        );
        assert_eq!(file("PRETTY_HOSTNAME='Lab  one'"), "Lab one");
        assert_eq!(file("PRETTY_HOSTNAME=plain"), "plain");
    }

    #[test]
    fn windows_the_computer_name() {
        assert_eq!(own_source("win32"), Some(Own::Env("COMPUTERNAME")));
        assert_eq!(named("win32", Some("DESKTOP-42"), HOST), "DESKTOP-42");
    }

    #[test]
    fn the_ladder_a_failed_or_empty_source_gives_the_first_label_then_the_plain_name() {
        assert_eq!(named("darwin", None, HOST), "Mac");
        assert_eq!(
            named(
                "linux",
                Some("CHASSIS=server\n"),
                "build-01.corp.example.com"
            ),
            "build-01"
        );
        assert_eq!(named("darwin", Some("  \n"), "studio.local"), "studio");
        assert_eq!(named("linux", None, "localhost"), "Linux machine");
        assert_eq!(named("darwin", None, ""), "Mac");
        assert_eq!(named("freebsd", None, ""), "Computer");
    }

    #[test]
    fn one_line_single_spaces_cut_to_what_localix_remote_keeps() {
        assert_eq!(
            tidy_name("  a\n\tb   c ").map(String::from).as_deref(),
            Some("a b c")
        );
        let long = "x".repeat(100);
        assert_eq!(
            named("win32", Some(&long), HOST).chars().count(),
            MACHINE_NAME_MAX
        );
        assert_eq!(tidy_name(""), None);
    }

    #[test]
    fn a_name_is_never_cut_inside_what_a_person_sees_as_one_character() {
        let flags = "🇨🇾".repeat(40);
        let kept = tidy_name(&flags).map_or_default(String::from);
        assert_eq!(kept, "🇨🇾".repeat(30));
        assert_eq!(
            tidy_name("\u{feff}a\u{a0}b").map(String::from).as_deref(),
            Some("a b")
        );
    }

    #[test]
    fn every_plain_name_is_a_name() {
        for platform in ["darwin", "linux", "win32", "aix"] {
            assert!(tidy_name(plain(platform)).is_some(), "{platform}");
        }
    }
}
