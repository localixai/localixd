//! Whether a command on PATH is an installed package, decided from where it leads and never by its
//! name: an npm package's command leads into `node_modules/<package>/` (npm and nvm, bun, pnpm,
//! Homebrew's node), a Python package's into the folder uv or pipx made for it.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::look::{Look, Pending};
use crate::names::{is_npm_name, pypi_name, pypi_normal};
use crate::path::{is_absolute, resolve};
use crate::path_index::PathCommand;
use crate::shim::shim_paths;

/// A pnpm shim is a few lines of shell; anything larger is a program, not a shim.
pub(crate) const SHIM_MAX_BYTES: usize = 8 * 1024;
/// A package manifest is read up to this size; a larger one is not a package we take.
pub(crate) const MANIFEST_MAX_BYTES: usize = 1024 * 1024;

const NODE_MODULES: &str = "/node_modules/";

/// A command that leads into a package, with the file it leads to and the package's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PackageCommand<'c> {
    pub(crate) command: &'c PathCommand,
    pub(crate) target: String,
    pub(crate) root: String,
}

/// The package a file lies in: the deepest `node_modules/<name>` (or `@scope/name`) above it.
fn package_root(file: &str) -> Option<(String, String)> {
    let at = file.rfind(NODE_MODULES)?;
    let after = file.get(at + NODE_MODULES.len()..)?;
    let mut parts = after.split('/');
    let first = parts.next().unwrap_or_default();
    let name = if first.starts_with('@') {
        format!("{first}/{}", parts.next().unwrap_or_default())
    } else {
        first.to_owned()
    };
    if !is_npm_name(&name) {
        return None;
    }
    let root = format!("{}{name}", file.get(..at + NODE_MODULES.len())?);
    Some((root, name))
}

/// What a command runs: a link's real file, or the package files a small shell shim names.
fn targets_of(command: &PathCommand, look: &mut Look<'_>) -> Result<Vec<String>, Pending> {
    if command.link {
        return Ok(look
            .real(&command.path)?
            .map(str::to_owned)
            .into_iter()
            .collect());
    }
    let small = look
        .stat(&command.path)?
        .is_some_and(|stat| stat.size <= SHIM_MAX_BYTES as u64);
    if !small {
        return Ok(Vec::new());
    }
    let Some(text) = look.head(&command.path, SHIM_MAX_BYTES)? else {
        return Ok(Vec::new());
    };
    if !text.starts_with("#!") {
        return Ok(Vec::new());
    }
    let mut targets = Vec::new();
    let mut pending = false;
    for path in shim_paths(text, &command.dir)
        .into_iter()
        .filter(|path| is_absolute(path))
    {
        match look.real(&path) {
            Ok(real) => targets.push(real.map_or(path, str::to_owned)),
            Err(Pending) => pending = true,
        }
    }
    if pending { Err(Pending) } else { Ok(targets) }
}

/// Every command on PATH that leads into an npm package, by package name, in PATH order. Every
/// command is followed at once: one not answered yet holds back the index, never the reads of
/// the others.
pub(crate) fn package_index<'c>(
    commands: &'c [PathCommand],
    look: &mut Look<'_>,
) -> Result<BTreeMap<String, Vec<PackageCommand<'c>>>, Pending> {
    let mut packages: BTreeMap<String, Vec<PackageCommand<'c>>> = BTreeMap::new();
    let mut pending = false;
    for command in commands {
        let Ok(targets) = targets_of(command, look) else {
            pending = true;
            continue;
        };
        for target in targets {
            let Some((root, name)) = package_root(&target) else {
                continue;
            };
            packages.entry(name).or_default().push(PackageCommand {
                command,
                target,
                root,
            });
        }
    }
    if pending { Err(Pending) } else { Ok(packages) }
}

/// The bin `npx <name>` runs, as npm picks it: the only one, or the one named after the package.
/// The manifest must name the package itself, so a folder that only looks like it is not taken.
pub(crate) fn default_bin(manifest: &Value, name: &str) -> Option<String> {
    let manifest = manifest.as_object()?;
    if manifest.get("name").and_then(Value::as_str) != Some(name) {
        return None;
    }
    match manifest.get("bin")? {
        Value::String(bin) => Some(bin.clone()),
        Value::Object(bins) => {
            let unscoped = name.split_once('/').map_or(name, |(_, rest)| rest);
            let value = if bins.len() == 1 {
                bins.values().next()
            } else {
                bins.get(unscoped)
            };
            value.and_then(Value::as_str).map(str::to_owned)
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => None,
    }
}

/// The first command on PATH that runs package `name`'s own bin: it leads into the package's
/// folder, the manifest there names the package, and the file is the bin `npx` would run.
pub(crate) fn npx_command<'c>(
    name: &str,
    packages: &BTreeMap<String, Vec<PackageCommand<'c>>>,
    look: &mut Look<'_>,
) -> Result<Option<&'c PathCommand>, Pending> {
    for found in packages.get(name).into_iter().flatten() {
        let manifest = look.head(&format!("{}/package.json", found.root), MANIFEST_MAX_BYTES)?;
        let parsed = manifest.and_then(|text| serde_json::from_str::<Value>(text).ok());
        let Some(bin) = parsed.and_then(|manifest| default_bin(&manifest, name)) else {
            continue;
        };
        let file = resolve(&found.root, &bin);
        let real = look.real(&file)?.map_or(file.as_str(), |real| real);
        if real == found.target {
            return Ok(Some(found.command));
        }
    }
    Ok(None)
}

/// The tool a path lies in, as uv (`…/uv/tools/<name>/bin/<file>`) and pipx
/// (`…/pipx/venvs/<name>/bin/<file>`) make it.
fn tool_of(path: &str) -> Option<&str> {
    let (before_file, file) = path.rsplit_once('/')?;
    let (before_bin, bin) = before_file.rsplit_once('/')?;
    let (before_tool, tool) = before_bin.rsplit_once('/')?;
    let kept = !file.is_empty()
        && bin == "bin"
        && !tool.is_empty()
        && (before_tool.ends_with("/uv/tools") || before_tool.ends_with("/pipx/venvs"));
    kept.then_some(tool)
}

/// The first command on PATH that `uvx <spec>` would run, installed: named like the package (the
/// command uvx runs) and a link into the folder uv or pipx keeps for that package alone.
pub(crate) fn uvx_command<'c>(
    spec: &str,
    commands: &'c [PathCommand],
    look: &mut Look<'_>,
) -> Result<Option<&'c PathCommand>, Pending> {
    let name = pypi_name(spec);
    for command in commands {
        if !command.link || command.name != name {
            continue;
        }
        let real = look.real(&command.path)?.unwrap_or_default();
        if tool_of(real).is_some_and(|tool| pypi_normal(tool) == pypi_normal(name)) {
            return Ok(Some(command));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_a_file_lies_in() {
        assert_eq!(
            package_root("/lib/node_modules/@example/agent/bin/run.js"),
            Some((
                "/lib/node_modules/@example/agent".to_owned(),
                "@example/agent".to_owned()
            ))
        );
        assert_eq!(
            package_root("/a/node_modules/x/node_modules/y/cli.js").map(|(_, name)| name),
            Some("y".to_owned())
        );
        assert_eq!(package_root("/usr/bin/x"), None);
        assert_eq!(package_root("/lib/node_modules/Bad/x"), None);
    }

    #[test]
    fn the_bin_npx_runs() {
        let one = serde_json::json!({ "name": "@a/b", "bin": { "x": "cli.js" } });
        assert_eq!(default_bin(&one, "@a/b").as_deref(), Some("cli.js"));
        let named = serde_json::json!({ "name": "@a/b", "bin": { "x": "x.js", "b": "b.js" } });
        assert_eq!(default_bin(&named, "@a/b").as_deref(), Some("b.js"));
        assert_eq!(
            default_bin(&serde_json::json!({ "name": "c", "bin": "c.js" }), "@a/b"),
            None
        );
    }

    #[test]
    fn the_folder_uv_or_pipx_keeps() {
        assert_eq!(
            tool_of("/h/.local/share/uv/tools/example-agent/bin/example-agent"),
            Some("example-agent")
        );
        assert_eq!(tool_of("/h/.local/pipx/venvs/x/bin/x"), Some("x"));
        assert_eq!(tool_of("/h/bin/x"), None);
    }
}
