//! Whether the optimised build may be timed: it exists, it is not older than any file it was
//! built from, and it holds the automation channel.
//!
//! The files are those of the dependency list the build writes beside the executable
//! (`geppio.d`: the sources and assets), and the ones it does not name: the root manifest,
//! every member's manifest, the lockfile and the toolchain file.
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::{Failure, paths::PERF_BUILD_COMMAND};

/// The start of the automation channel's protocol name, which every build with the channel
/// holds and a build without it does not (the reverse of `xtask check release-binary`).
pub const CHANNEL_MARK: &[u8] = b"geppio-automation-v";

/// Whether `bytes` (an executable) hold [`CHANNEL_MARK`].
pub fn holds_channel(bytes: &[u8]) -> bool {
    bytes
        .windows(CHANNEL_MARK.len())
        .any(|window| window == CHANNEL_MARK)
}

/// The files the first rule of a dependency list names (`target: file file…`): the words
/// after the first `: `, where `\ ` is a space inside a name.
pub fn dependency_list(text: &str) -> Vec<PathBuf> {
    let rule = text.lines().next().unwrap_or("");
    let Some((_, files)) = rule.split_once(": ") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut name = String::new();
    let mut chars = files.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&' ') => {
                name.push(' ');
                chars.next();
            }
            ' ' | '\t' => {
                if !name.is_empty() {
                    found.push(PathBuf::from(std::mem::take(&mut name)));
                }
            }
            c => name.push(c),
        }
    }
    if !name.is_empty() {
        found.push(PathBuf::from(name));
    }
    found
}

/// The lines of the table `header` (`[workspace]`) of a manifest's text.
fn table<'a>(manifest: &'a str, header: &'a str) -> impl Iterator<Item = &'a str> {
    manifest
        .lines()
        .map(str::trim)
        .skip_while(move |line| *line != header)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
}

/// The members of the root manifest's `[workspace]` table: the quoted paths of its
/// `members` array, on one line or several.
pub fn workspace_members(manifest: &str) -> Vec<String> {
    let mut lines = manifest.lines().map(str::trim);
    if !lines.any(|line| line == "[workspace]") {
        return Vec::new();
    }
    let mut members = Vec::new();
    let mut inside = false;
    for line in lines {
        if !inside {
            if line.starts_with('[') {
                break;
            }
            let Some(rest) = line.strip_prefix("members") else {
                continue;
            };
            let Some(array) = rest.trim_start().strip_prefix('=') else {
                continue;
            };
            inside = true;
            if quoted(
                array.trim_start().strip_prefix('[').unwrap_or(""),
                &mut members,
            ) {
                break;
            }
        } else if quoted(line, &mut members) {
            break;
        }
    }
    members
}

/// Adds the double-quoted strings of `text` to `found`, up to a `]` outside a string;
/// whether that `]` came.
fn quoted(text: &str, found: &mut Vec<String>) -> bool {
    let mut current: Option<String> = None;
    for c in text.chars() {
        match current.take() {
            Some(name) if c == '"' => found.push(name),
            Some(mut name) => {
                name.push(c);
                current = Some(name);
            }
            None => match c {
                '"' => current = Some(String::new()),
                ']' => return true,
                '#' => return false,
                _ => {}
            },
        }
    }
    false
}

/// The workspace version in the root manifest's text: the `version` of its
/// `[workspace.package]` table, when it is at most 64 letters, digits, `.`, `+` and `-` and
/// does not start with `.`.
pub fn workspace_version(manifest: &str) -> Option<String> {
    let value = table(manifest, "[workspace.package]").find_map(|line| {
        let rest = line.strip_prefix("version")?;
        rest.trim_start().strip_prefix('=').map(str::trim)
    })?;
    let version = value.strip_prefix('"')?.strip_suffix('"')?;
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-');
    (!version.is_empty()
        && version.len() <= 64
        && !version.starts_with('.')
        && version.chars().all(allowed))
    .then(|| version.to_owned())
}

/// The newest of `sources` modified after `built`, if any.
pub fn newer_source(
    built: SystemTime,
    sources: &[(PathBuf, SystemTime)],
) -> Option<&(PathBuf, SystemTime)> {
    sources
        .iter()
        .filter(|(_, modified)| *modified > built)
        .max_by_key(|(_, modified)| *modified)
}

/// The files the build depends on that its dependency list does not name: the root
/// manifest, each member's manifest, the lockfile and the toolchain file of the workspace
/// at `root`.
pub fn manifests(root: &Path) -> Result<Vec<PathBuf>, String> {
    let manifest = root.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest)
        .map_err(|e| format!("{} cannot be read ({e})", manifest.display()))?;
    let mut files = vec![
        manifest,
        root.join("Cargo.lock"),
        root.join("rust-toolchain.toml"),
    ];
    for member in workspace_members(&text) {
        let path = member
            .split('/')
            .fold(root.to_path_buf(), |path, part| path.join(part));
        files.push(path.join("Cargo.toml"));
    }
    Ok(files)
}

/// Whether `executable`, built from the workspace at `root`, may be timed: it exists, it is
/// newer than every file its dependency list (the `.d` file beside it) and [`manifests`]
/// name, none of them is gone, and it holds the automation channel. A failure that names the
/// build command otherwise.
pub fn current(root: &Path, executable: &Path) -> Result<(), Failure> {
    let again = |why: String| Failure::new(format!("{why}; build it with: {PERF_BUILD_COMMAND}"));
    let built = std::fs::metadata(executable)
        .and_then(|m| m.modified())
        .map_err(|_| again(format!("{} is missing", executable.display())))?;
    let list = executable.with_extension("d");
    let text = std::fs::read_to_string(&list)
        .map_err(|e| again(format!("{} cannot be read ({e})", list.display())))?;
    let mut files = dependency_list(&text);
    if files.is_empty() {
        return Err(again(format!("{} names no file", list.display())));
    }
    files.extend(manifests(root).map_err(again)?);
    let mut sources = Vec::with_capacity(files.len());
    for file in files {
        match std::fs::metadata(&file).and_then(|m| m.modified()) {
            Ok(modified) => sources.push((file, modified)),
            Err(_) => {
                return Err(again(format!(
                    "{} was built from {}, which is gone",
                    executable.display(),
                    file.display()
                )));
            }
        }
    }
    if let Some((path, _)) = newer_source(built, &sources) {
        return Err(again(format!(
            "{} is older than {}",
            executable.display(),
            path.display()
        )));
    }
    let bytes = std::fs::read(executable)
        .map_err(|e| again(format!("{} cannot be read ({e})", executable.display())))?;
    if holds_channel(&bytes) {
        Ok(())
    } else {
        Err(again(format!(
            "{} holds no automation channel",
            executable.display()
        )))
    }
}
