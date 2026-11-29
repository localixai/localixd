//! A command line read against [`super::spec`] exactly as commander 15.1.0 reads one
//! (`lib/command.js`: `parseOptions`, `_parseCommand`, `_dispatchHelpCommand`,
//! `_checkNumberOfArguments`, and the errors' words), so every line is taken, refused or answered
//! with its help as there, in the same order. Options are read level by level: the root reads what
//! it knows anywhere on the line (`-v` prints the version even after a command's name), and hands
//! on its operands and everything from the first option it does not know.

use super::Command;
use super::given::Given;
use super::spec::{Spec, Takes};
use super::suggest::similar;

/// What a command line comes to.
#[derive(Debug)]
pub(crate) enum Outcome {
    /// A command to run (boxed: the outcome is the error side of every step of the reading).
    Run(Box<Command>),
    /// A command's help: asked for (stdout, exit 0), or a group named without one of its
    /// commands (stderr, a usage error). `path` is the command and its ancestors, the root first.
    Help {
        /// The root, then each command down to the one whose help it is.
        path: Vec<&'static Spec>,
        /// Whether it is said as an error.
        error: bool,
    },
    /// `-v`, `--version`.
    Version,
    /// A usage error, in commander's words (`error: …`).
    Usage(String),
}

/// What one level's reading of its options left: operands, and the first option it does not
/// know with everything after it.
struct Read {
    operands: Vec<String>,
    unknown: Vec<String>,
}

/// Reads `args` (the program's name not among them) against `root`.
#[must_use]
pub(crate) fn parse(root: &'static Spec, args: Vec<String>) -> Outcome {
    // Nothing asked: the help, on stdout, as `localixd --help` gives it.
    let args = if args.is_empty() {
        vec!["--help".to_owned()]
    } else {
        args
    };
    let mut path = vec![root];
    command(&mut path, Vec::new(), args).unwrap_or_else(|ended| ended)
}

fn help(path: &[&'static Spec], error: bool) -> Outcome {
    Outcome::Help {
        path: path.to_vec(),
        error,
    }
}

/// A group has commander's implicit `help [command]`; a command that runs has none.
pub(super) const fn has_help_command(spec: &Spec) -> bool {
    !spec.commands.is_empty() && spec.run.is_none()
}

fn find(spec: &'static Spec, name: &str) -> Option<&'static Spec> {
    spec.commands.iter().find(|each| each.name == name)
}

/// One level (`_parseCommand`): its options read, then a command of it dispatched, its help
/// given, or the command run with its arguments checked.
fn command(
    path: &mut Vec<&'static Spec>,
    mut operands: Vec<String>,
    unknown: Vec<String>,
) -> Result<Outcome, Outcome> {
    let Some(&spec) = path.last() else {
        return Err(Outcome::Usage("error: no command".to_owned()));
    };
    let mut given = Given::default();
    let read = options(spec, &mut given, unknown)?;
    operands.extend(read.operands);
    let unknown = read.unknown;
    if let Some(first) = operands.first() {
        if let Some(sub) = find(spec, first) {
            path.push(sub);
            operands.remove(0);
            return command(path, operands, unknown);
        }
        if has_help_command(spec) && first == "help" {
            return Ok(help_command(path, operands.get(1).map(String::as_str)));
        }
    }
    if spec.run.is_none() && operands.is_empty() && unknown.is_empty() {
        return Ok(help(path, true));
    }
    if unknown.iter().any(|arg| arg == "-h" || arg == "--help") {
        return Ok(help(path, false));
    }
    let Some(run) = spec.run else {
        if let Some(first) = operands.first() {
            return Err(unknown_command(spec, first));
        }
        if let Some(first) = unknown.first() {
            return Err(unknown_option(path, first));
        }
        return Ok(help(path, true));
    };
    if let Some(first) = unknown.first() {
        return Err(unknown_option(path, first));
    }
    arguments(spec, &operands)?;
    given.args = operands;
    Ok(Outcome::Run(Box::new(run(given))))
}

/// `help [command]` (`_dispatchHelpCommand`): this level's help, a command's, or, for a name
/// none of its commands has, this level's as an error.
fn help_command(path: &mut Vec<&'static Spec>, name: Option<&str>) -> Outcome {
    let Some(name) = name else {
        return help(path, false);
    };
    let Some(&spec) = path.last() else {
        return help(path, true);
    };
    match find(spec, name) {
        Some(sub) => {
            path.push(sub);
            help(path, false)
        }
        None => help(path, true),
    }
}

/// `arg.length > 1 && arg[0] === '-'`.
fn maybe_option(arg: &str) -> bool {
    arg.starts_with('-') && arg.chars().nth(1).is_some()
}

/// `-5`, `-.5`, `-1e3`: a number, an operand for a command with no commands of its own (no
/// option of ours is a digit). commander: `/^-(\d+|\d*\.\d+)([eE][+-]?\d+)?$/`.
fn negative_number(arg: &str) -> bool {
    let Some(rest) = arg.strip_prefix('-') else {
        return false;
    };
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let whole = digits(rest);
    let mut at = whole;
    if rest.as_bytes().get(at) == Some(&b'.') {
        let fraction = digits(rest.get(at + 1..).unwrap_or_default());
        if fraction == 0 {
            return false;
        }
        at += 1 + fraction;
    } else if whole == 0 {
        return false;
    }
    let Some(exponent) = rest.get(at..).filter(|tail| !tail.is_empty()) else {
        return true;
    };
    let Some(after) = exponent.strip_prefix(['e', 'E']) else {
        return false;
    };
    let after = after.strip_prefix(['+', '-']).unwrap_or(after);
    !after.is_empty() && digits(after) == after.len()
}

/// One level's options (`parseOptions`): each it knows is taken wherever it stands; the first
/// it does not know sends it and everything after it on, operands with them.
fn options(spec: &Spec, given: &mut Given, args: Vec<String>) -> Result<Read, Outcome> {
    let mut read = Read {
        operands: Vec::with_capacity(args.len()),
        unknown: Vec::new(),
    };
    let mut onward = false;
    let mut args = args.into_iter();
    let mut group: Option<String> = None;
    while let Some(arg) = group.take().or_else(|| args.next()) {
        if arg == "--" {
            if onward {
                read.unknown.push(arg);
                read.unknown.extend(args);
            } else {
                read.operands.extend(args);
            }
            break;
        }
        if maybe_option(&arg)
            && let Some(option) = spec.options.iter().find(|each| each.is(&arg))
        {
            match option.takes {
                Takes::Version => return Err(Outcome::Version),
                Takes::Nothing => given.set(option.long, None),
                Takes::Value => {
                    let Some(value) = args.next() else {
                        let flags = option.flags;
                        return Err(Outcome::Usage(format!(
                            "error: option '{flags}' argument missing"
                        )));
                    };
                    given.set(option.long, Some(value));
                }
            }
            continue;
        }
        if short_group(spec, given, &arg, &mut group)? {
            continue;
        }
        if let Some((name, value)) = arg.strip_prefix("--").and_then(|rest| rest.split_once('='))
            && !name.is_empty()
            && let Some(option) = spec
                .options
                .iter()
                .find(|each| each.long.strip_prefix("--") == Some(name))
            && option.takes == Takes::Value
        {
            given.set(option.long, Some(value.to_owned()));
            continue;
        }
        if !onward && maybe_option(&arg) && !(spec.commands.is_empty() && negative_number(&arg)) {
            onward = true;
        }
        if onward {
            read.unknown.push(arg);
        } else {
            read.operands.push(arg);
        }
    }
    Ok(read)
}

/// `-abc`: `-a` taken when this level knows it, a value from the rest when it takes one, else
/// the rest read next as `-bc`. True when it was taken.
fn short_group(
    spec: &Spec,
    given: &mut Given,
    arg: &str,
    group: &mut Option<String>,
) -> Result<bool, Outcome> {
    let mut chars = arg.chars();
    let (Some('-'), Some(letter)) = (chars.next(), chars.next()) else {
        return Ok(false);
    };
    let rest: String = chars.collect();
    if letter == '-' || rest.is_empty() {
        return Ok(false);
    }
    let short = format!("-{letter}");
    let Some(option) = spec.options.iter().find(|each| each.short == Some(&short)) else {
        return Ok(false);
    };
    match option.takes {
        Takes::Version => Err(Outcome::Version),
        Takes::Value => {
            given.set(option.long, Some(rest));
            Ok(true)
        }
        Takes::Nothing => {
            given.set(option.long, None);
            *group = Some(format!("-{rest}"));
            Ok(true)
        }
    }
}

/// The arguments' count (`_checkNumberOfArguments`): each required one given, none too many.
fn arguments(spec: &Spec, operands: &[String]) -> Result<(), Outcome> {
    for (index, arg) in spec.args.iter().enumerate() {
        if arg.required && operands.get(index).is_none() {
            let name = arg.name;
            return Err(Outcome::Usage(format!(
                "error: missing required argument '{name}'"
            )));
        }
    }
    if spec.args.last().is_some_and(|last| last.variadic) || operands.len() <= spec.args.len() {
        return Ok(());
    }
    let expected = spec.args.len();
    let plural = if expected == 1 { "" } else { "s" };
    Err(Outcome::Usage(format!(
        "error: too many arguments for '{}'. Expected {expected} argument{plural} but got {}: {}.",
        spec.name,
        operands.len(),
        operands.join(", ")
    )))
}

fn unknown_command(spec: &Spec, name: &str) -> Outcome {
    let mut names: Vec<&str> = spec.commands.iter().map(|each| each.name).collect();
    if has_help_command(spec) {
        names.push("help");
    }
    let suggestion = similar(name, &names);
    Outcome::Usage(format!("error: unknown command '{name}'{suggestion}"))
}

/// An option no level knows; a `--long` one with the closest known `--long` options of this
/// level and its ancestors, the help option among them.
fn unknown_option(path: &[&'static Spec], flag: &str) -> Outcome {
    let mut suggestion = String::new();
    if flag.starts_with("--") {
        let mut longs: Vec<&str> = Vec::new();
        for spec in path.iter().rev() {
            longs.extend(spec.options.iter().map(|each| each.long));
            longs.push("--help");
        }
        suggestion = similar(flag, &longs);
    }
    Outcome::Usage(format!("error: unknown option '{flag}'{suggestion}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_numbers_are_read_as_commander_reads_them() {
        for yes in ["-5", "-.5", "-1.25", "-1e3", "-2E-7", "-0"] {
            assert!(negative_number(yes), "{yes}");
        }
        for no in ["-", "-.", "-e3", "-1e", "-1.", "-x", "--5", "-5a", "-1e+"] {
            assert!(!negative_number(no), "{no}");
        }
    }
}
