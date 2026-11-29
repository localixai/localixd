//! A command's help, as commander 15.1.0 prints it (`lib/help.js` `formatHelp`, `formatItem`,
//! `boxWrap`, no colours): the usage, the description wrapped to the width, then arguments,
//! options and commands, each term padded to the longest and its description wrapped beside it.
//! The width is the terminal's when the help goes to one, else 80, as commander takes it.

use std::io::IsTerminal as _;

use super::parse::has_help_command;
use super::spec::Spec;

/// The width when the help goes to no terminal.
const NO_TERMINAL: usize = 80;
/// Below this many columns a description is not wrapped (`minWidthToWrap`).
const MIN_WRAP: usize = 40;
/// Before every item, and between a term and its description.
const INDENT: usize = 2;

/// The width help is wrapped to on stdout (`error` false) or stderr: the terminal's columns, or
/// 80 when it is not a terminal.
#[must_use]
pub(crate) fn width(error: bool) -> usize {
    let columns = if error {
        let stderr = std::io::stderr();
        stderr
            .is_terminal()
            .then(|| rustix::termios::tcgetwinsize(&stderr).ok())
            .flatten()
    } else {
        let stdout = std::io::stdout();
        stdout
            .is_terminal()
            .then(|| rustix::termios::tcgetwinsize(&stdout).ok())
            .flatten()
    };
    columns
        .map(|size| usize::from(size.ws_col))
        .filter(|columns| *columns > 0)
        .unwrap_or(NO_TERMINAL)
}

/// `<name>` or `[name]`, `...` after a variadic one.
fn arg_term(name: &str, required: bool, variadic: bool) -> String {
    let dots = if variadic { "..." } else { "" };
    if required {
        format!("<{name}{dots}>")
    } else {
        format!("[{name}{dots}]")
    }
}

fn args_text(spec: &Spec) -> String {
    spec.args
        .iter()
        .map(|arg| arg_term(arg.name, arg.required, arg.variadic))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A command as its parent's help lists it: its name, `[options]` when it has any, its
/// arguments.
fn command_term(spec: &Spec) -> String {
    let mut term = spec.name.to_owned();
    if !spec.options.is_empty() {
        term.push_str(" [options]");
    }
    let args = args_text(spec);
    if !args.is_empty() {
        term.push(' ');
        term.push_str(&args);
    }
    term
}

/// `localixd devices add [options] [name]`: the ancestors' names, the command's, then
/// `[options]` (the help option is always one), `[command]` for a group, the arguments.
fn usage(path: &[&Spec]) -> String {
    let mut words: Vec<String> = path.iter().map(|spec| spec.name.to_owned()).collect();
    words.push("[options]".to_owned());
    if let Some(spec) = path.last() {
        if !spec.commands.is_empty() {
            words.push("[command]".to_owned());
        }
        let args = args_text(spec);
        if !args.is_empty() {
            words.push(args);
        }
    }
    words.join(" ")
}

/// Wraps each line of `text` at `width` columns, a word never split, the space at a break
/// dropped (`boxWrap`); below [`MIN_WRAP`] it is left as it is.
#[must_use]
pub(crate) fn wrap(text: &str, width: usize) -> String {
    if width < MIN_WRAP {
        return text.to_owned();
    }
    let mut lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut chunks = chunks(line).into_iter();
        let Some(first) = chunks.next() else {
            lines.push(String::new());
            continue;
        };
        let mut current = first.to_owned();
        let mut used = first.chars().count();
        for chunk in chunks {
            let wide = chunk.chars().count();
            if used + wide <= width {
                current.push_str(chunk);
                used += wide;
                continue;
            }
            lines.push(std::mem::take(&mut current));
            let next = chunk.trim_start();
            current.push_str(next);
            used = next.chars().count();
        }
        lines.push(current);
    }
    lines.join("\n")
}

/// The line's words, each with the spaces before it (`/[\s]*[^\s]+/g`); spaces at the end are
/// none of them.
fn chunks(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_word = false;
    for (at, ch) in line.char_indices() {
        if ch.is_whitespace() {
            if in_word {
                out.push(line.get(start..at).unwrap_or_default());
                start = at;
                in_word = false;
            }
        } else {
            in_word = true;
        }
    }
    if in_word {
        out.push(line.get(start..).unwrap_or_default());
    }
    out
}

/// One item: the term padded to `term_width`, its description wrapped beside it.
fn item(term: &str, term_width: usize, description: &str, width: usize) -> String {
    let indent = " ".repeat(INDENT);
    if description.is_empty() {
        return format!("{indent}{term}");
    }
    let padded = format!("{term:<term_width$}");
    let room = width.checked_sub(term_width + 2 * INDENT);
    // A description with a line that starts with a space is taken as laid out already.
    let preformatted = description
        .split('\n')
        .skip(1)
        .any(|line| line.starts_with([' ', '\t']));
    let described = match room {
        Some(room) if room >= MIN_WRAP && !preformatted => {
            wrap(description, room).replace('\n', &format!("\n{}", " ".repeat(term_width + INDENT)))
        }
        Some(_) | None => description.to_owned(),
    };
    let described = described.replace('\n', &format!("\n{indent}"));
    format!("{indent}{padded}{indent}{described}")
}

/// The help of the last command of `path` (the root first), at `width` columns, as commander
/// writes it, ending in a newline; the root's footer is the caller's.
#[must_use]
pub(crate) fn format(path: &[&Spec], width: usize) -> String {
    let Some(spec) = path.last() else {
        return String::new();
    };
    let mut options: Vec<(String, &str)> = spec
        .options
        .iter()
        .map(|option| (option.flags.to_owned(), option.description))
        .collect();
    options.push(("-h, --help".to_owned(), "display help for command"));
    let mut commands: Vec<(String, &str)> = spec
        .commands
        .iter()
        .map(|each| (command_term(each), each.description))
        .collect();
    if has_help_command(spec) {
        commands.push(("help [command]".to_owned(), "display help for command"));
    }
    let args: Vec<(String, &str)> = if spec.args.iter().any(|arg| !arg.description.is_empty()) {
        spec.args
            .iter()
            .map(|arg| (arg.name.to_owned(), arg.description))
            .collect()
    } else {
        Vec::new()
    };
    let term_width = [&options, &commands, &args]
        .iter()
        .flat_map(|list| list.iter().map(|(term, _)| term.chars().count()))
        .max()
        .unwrap_or(0);
    let mut out = vec![format!("Usage: {}", usage(path)), String::new()];
    if !spec.description.is_empty() {
        out.push(wrap(spec.description, width));
        out.push(String::new());
    }
    for (heading, list) in [
        ("Arguments:", &args),
        ("Options:", &options),
        ("Commands:", &commands),
    ] {
        if list.is_empty() {
            continue;
        }
        out.push(heading.to_owned());
        out.extend(
            list.iter()
                .map(|(term, description)| item(term, term_width, description, width)),
        );
        out.push(String::new());
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_breaks_between_words_at_the_width() {
        let text = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll mmmm";
        let wrapped = wrap(text, 40);
        assert!(wrapped.lines().all(|line| line.chars().count() <= 40));
        assert_eq!(wrapped.replace('\n', " "), text);
    }

    #[test]
    fn a_narrow_width_is_not_wrapped() {
        assert_eq!(wrap("a b c", 10), "a b c");
    }
}
