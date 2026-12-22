//! `check geppui`: the component libraries come from GeppUI's repository beside this one.
//!
//! The root manifest takes each library from `../GeppUI/src/<crate>` by that relative path
//! ([`LIBRARIES`]; `check policy` refuses every other path that leaves the repository).
//! `../GeppUI` is a folder, never a symbolic link, and the top folder of a Git repository of
//! its own, whose `HEAD` is the commit [`RECORD`] holds, which has no uncommitted change and
//! no file Git is told not to compare (assume-unchanged or skip-worktree): a build reads only
//! a recorded commit. Its root manifest names GeppUI's repository, pins the UI framework at
//! this workspace's commit and turns on no test-only feature for the libraries, and neither
//! its `src/`, nor a library's folder, nor anything under them is a symbolic link.
//!
//! The libraries' own rules run on GeppUI's files in the other checks: the crate directions,
//! the manifests, `unsafe`, the product's names and no code from outside a library's folder in
//! `check policy`, the pt-BR catalog texts in `check i18n`, the size limit and its allowances
//! in `check size`. Their paths start with [`SOURCES`].

use std::collections::BTreeSet;

use crate::manifest::{self, Manifest};
use crate::policy::{UI_FRAMEWORK_CRATES, UI_FRAMEWORK_REPOSITORY};
use crate::report::{Violation, ascii};
use crate::tree::{Entry, Kind};

/// GeppUI's folder, relative to this repository's root.
pub const FOLDER: &str = "../GeppUI";
/// GeppUI's root manifest.
pub const ROOT_MANIFEST: &str = "../GeppUI/Cargo.toml";
/// The folder of GeppUI's libraries: every file the libraries' rules read starts so.
pub const SOURCES: &str = "../GeppUI/src/";
/// The tracked file that records the GeppUI commit this workspace builds.
pub const RECORD: &str = "xtask/geppui-commit.txt";
/// GeppUI's repository, as its root manifest names it.
pub const REPOSITORY: &str = "https://github.com/GeppLabs/GeppUI";
/// Each library and the one path the root manifest's `[workspace.dependencies]` takes it from.
pub const LIBRARIES: [(&str, &str); 3] = [
    ("geppui-board", "../GeppUI/src/geppui-board"),
    ("geppui", "../GeppUI/src/geppui"),
    ("geppui-board-view", "../GeppUI/src/geppui-board-view"),
];
/// The length of a commit name in GeppUI's object format (SHA-256), in hexadecimal digits.
const COMMIT_LENGTH: usize = 64;
/// How many files a violation names.
const SHOWN_FILES: usize = 3;

/// Whether the file at `path` (relative to this repository's root) is one of the libraries'.
pub fn is_library(path: &str) -> bool {
    path.starts_with(SOURCES)
}

/// What [`FOLDER`] is, as the file system and Git see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folder {
    Missing,
    /// A symbolic link or another reparse point, whatever it points to.
    Link,
    /// Not the top folder of a Git repository; why, as Git or the file system says it.
    NotRepository(String),
    Repository {
        /// The commit checked out; `None` when there is none.
        head: Option<String>,
        /// One line per uncommitted change, untracked files included (`git status --porcelain`).
        changes: Vec<String>,
        /// The tracked files Git is told not to compare with the commit (marked
        /// assume-unchanged or skip-worktree, `git ls-files -v`): a change there would not show.
        marked: Vec<String>,
    },
}

/// What `check geppui` reads. A file that could not be found is `None`.
pub struct Inputs<'a> {
    /// The text of [`RECORD`].
    pub record: Option<&'a str>,
    pub folder: &'a Folder,
    /// This repository's root manifest.
    pub root_manifest: Option<&'a str>,
    /// GeppUI's root manifest ([`ROOT_MANIFEST`]).
    pub geppui_manifest: Option<&'a str>,
    /// The entries under [`SOURCES`], with their paths from this repository's root.
    pub entries: &'a [Entry],
    /// Which of `../GeppUI/src` and the libraries' folders ([`LIBRARIES`]) are symbolic links.
    pub links: &'a [String],
}

pub fn check(inputs: &Inputs<'_>) -> Vec<Violation> {
    let mut violations = Vec::new();
    let record = match inputs.record.map(parse_record) {
        Some(Ok(commit)) => Some(commit),
        Some(Err(violation)) => {
            violations.push(violation);
            None
        }
        None => {
            violations.push(Violation::new(
                RECORD,
                "file not found: it records the GeppUI commit this workspace builds (the 64 \
                 hexadecimal digits of GeppUI's delivered commit, after `#` comment lines)",
            ));
            None
        }
    };
    let found = check_folder(inputs.folder, record.as_deref(), &mut violations);
    if let Some(root_manifest) = inputs.root_manifest {
        violations.extend(check_root_libraries(root_manifest));
    }
    if found {
        match inputs.geppui_manifest {
            Some(text) => {
                let pin = inputs.root_manifest.and_then(crate::policy::framework_pin);
                violations.extend(check_geppui_manifest(text, pin.as_deref()));
            }
            None => violations.push(Violation::new(
                ROOT_MANIFEST,
                format!("file not found: {FOLDER} must hold GeppUI's workspace ({REPOSITORY})"),
            )),
        }
    }
    let links: BTreeSet<&str> = inputs
        .entries
        .iter()
        .filter(|entry| entry.kind == Kind::Link)
        .map(|entry| entry.path.as_str())
        .chain(inputs.links.iter().map(String::as_str))
        .collect();
    for path in links {
        violations.push(Violation::new(
            path,
            "symbolic links are not allowed here: the build would read outside GeppUI",
        ));
    }
    violations
}

/// The first [`SHOWN_FILES`] of `lines`, trimmed, then `...` when there are more.
fn shown(lines: &[String]) -> String {
    let mut shown: Vec<&str> = lines.iter().take(SHOWN_FILES).map(|l| l.trim()).collect();
    if lines.len() > SHOWN_FILES {
        shown.push("...");
    }
    shown.join("; ")
}

/// The recorded commit: `#` comment lines and one value line of [`COMMIT_LENGTH`] lowercase
/// hexadecimal digits.
pub fn parse_record(text: &str) -> Result<String, Violation> {
    let mut values = text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty() && !line.starts_with('#'));
    let Some((index, value)) = values.next() else {
        return Err(Violation::new(
            RECORD,
            "no commit: write the 64 hexadecimal digits of GeppUI's delivered commit",
        ));
    };
    if let Some((extra, _)) = values.next() {
        return Err(Violation::at(
            RECORD,
            extra + 1,
            "a second value line: the file records one commit",
        ));
    }
    let value = value.trim();
    let commit = value.len() == COMMIT_LENGTH
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if commit {
        Ok(value.to_owned())
    } else {
        Err(Violation::at(
            RECORD,
            index + 1,
            format!(
                "`{}` is not a commit of GeppUI: 64 lowercase hexadecimal digits",
                ascii(value)
            ),
        ))
    }
}

/// The folder against the record. Returns whether the folder is a repository whose files can
/// be read.
fn check_folder(folder: &Folder, record: Option<&str>, violations: &mut Vec<Violation>) -> bool {
    let clone = format!(
        "clone GeppUI ({REPOSITORY}) beside this repository, as {FOLDER}, and check out the \
         commit {RECORD} records"
    );
    let (head, changes, marked) = match folder {
        Folder::Missing => {
            violations.push(Violation::new(FOLDER, format!("not found: {clone}")));
            return false;
        }
        Folder::Link => {
            violations.push(Violation::new(
                FOLDER,
                format!("a symbolic link: GeppUI is a folder of its own; {clone}"),
            ));
            return false;
        }
        Folder::NotRepository(reason) => {
            violations.push(Violation::new(
                FOLDER,
                format!("not a Git repository of its own ({reason}): {clone}"),
            ));
            return false;
        }
        Folder::Repository {
            head,
            changes,
            marked,
        } => (head, changes, marked),
    };
    match (head, record) {
        (None, _) => violations.push(Violation::new(
            FOLDER,
            format!("no commit is checked out: check out the commit {RECORD} records"),
        )),
        (Some(head), Some(record)) if head != record => violations.push(Violation::new(
            FOLDER,
            format!(
                "HEAD is {head}, but {RECORD} records {record}: check out the recorded commit \
                 in {FOLDER}, or record there the GeppUI commit this delivery uses, once it \
                 is delivered in GeppUI"
            ),
        )),
        _ => {}
    }
    if !changes.is_empty() {
        violations.push(Violation::new(
            FOLDER,
            format!(
                "{} uncommitted change(s) ({}): a build reads only a recorded commit; deliver \
                 the change in GeppUI first and record its commit in {RECORD}",
                changes.len(),
                shown(changes)
            ),
        ));
    }
    if !marked.is_empty() {
        violations.push(Violation::new(
            FOLDER,
            format!(
                "{} file(s) marked so that Git does not compare them with the commit \
                 (assume-unchanged or skip-worktree: {}): a change there would not show; clear \
                 the marks in {FOLDER} (`git update-index --no-assume-unchanged \
                 --no-skip-worktree <file>`)",
                marked.len(),
                shown(marked)
            ),
        ));
    }
    true
}

/// The root manifest's `[workspace.dependencies]` takes each library from its path beside
/// the repository ([`LIBRARIES`]).
fn check_root_libraries(root_manifest: &str) -> Vec<Violation> {
    let manifest = Manifest::parse(root_manifest);
    let entries = manifest
        .table("workspace.dependencies")
        .map(|table| table.entries.as_slice())
        .unwrap_or_default();
    LIBRARIES
        .iter()
        .filter(|(name, folder)| {
            let path = entries
                .iter()
                .find(|entry| entry.key == *name)
                .and_then(|entry| manifest::inline_table(&entry.value))
                .and_then(|fields| {
                    fields
                        .into_iter()
                        .find(|(key, _)| key == "path")
                        .and_then(|(_, value)| manifest::string(&value))
                });
            path.as_deref() != Some(*folder)
        })
        .map(|(name, folder)| {
            Violation::new(
                crate::policy::ROOT_MANIFEST,
                format!(
                    "`[workspace.dependencies]` must take `{name}` from GeppUI beside this \
                     repository: `{name} = {{ path = \"{folder}\" }}`"
                ),
            )
        })
        .collect()
}

/// GeppUI's root manifest names GeppUI's repository, pins the UI framework at `pin`, this
/// workspace's commit (not compared when this workspace has none: `check policy` says why),
/// and turns on no test-only feature in its `[workspace.dependencies]`, which every library
/// would take into this workspace's shipped build.
fn check_geppui_manifest(text: &str, pin: Option<&str>) -> Vec<Violation> {
    let manifest = Manifest::parse(text);
    let mut violations = crate::policy::check_lines(ROOT_MANIFEST, &manifest);
    violations.extend(crate::policy::check_workspace_features(
        ROOT_MANIFEST,
        &manifest,
    ));
    let repository = manifest
        .table("workspace.package")
        .and_then(|table| table.get("repository"))
        .and_then(manifest::string);
    if repository.as_deref() != Some(REPOSITORY) {
        let found = repository.map_or_else(|| "missing".to_owned(), |url| format!("`{url}`"));
        violations.push(Violation::new(
            ROOT_MANIFEST,
            format!(
                "`[workspace.package] repository` is {found}, not {REPOSITORY}: {FOLDER} must \
                 be GeppUI's repository"
            ),
        ));
    }
    let Some(pin) = pin else {
        return violations;
    };
    let entries = manifest
        .table("workspace.dependencies")
        .map(|table| table.entries.as_slice())
        .unwrap_or_default();
    for name in UI_FRAMEWORK_CRATES {
        let entry = entries.iter().find(|entry| entry.key == name);
        let fields = entry.and_then(|entry| manifest::inline_table(&entry.value));
        let field = |key: &str| {
            fields
                .iter()
                .flatten()
                .find(|(field, _)| field == key)
                .and_then(|(_, value)| manifest::string(value))
        };
        let message = match (entry, field("git"), field("rev")) {
            // GeppUI's libraries need only the first framework crate.
            (None, ..) if name != UI_FRAMEWORK_CRATES[0] => continue,
            (Some(_), Some(url), Some(rev)) if url == UI_FRAMEWORK_REPOSITORY && rev == pin => {
                continue;
            }
            (Some(_), Some(url), Some(rev)) if url == UI_FRAMEWORK_REPOSITORY => format!(
                "`{name}` is at `rev` {rev}, this workspace pins {pin}: GeppUI and GeppIO move \
                 to a UI framework release together"
            ),
            _ => format!(
                "`{name}` must come from {UI_FRAMEWORK_REPOSITORY} at this workspace's `rev` \
                 {pin}"
            ),
        };
        let violation = match entry {
            Some(entry) => Violation::at(ROOT_MANIFEST, entry.line, message),
            None => Violation::new(ROOT_MANIFEST, message),
        };
        violations.push(violation);
    }
    violations
}

#[cfg(test)]
mod tests;
