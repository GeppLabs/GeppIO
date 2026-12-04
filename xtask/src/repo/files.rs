//! Rules about files as a whole: which must exist, the licence text, symbolic links,
//! absolute machine paths and the Git authority paragraph.

use geppio_core::digest::sha256_hex;

use crate::report::Violation;
use crate::tree::{Entry, Kind};

pub const REQUIRED_FILES: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    "CHANGELOG.md",
    "LICENSE",
    "README.md",
    "Cargo.lock",
    "rust-toolchain.toml",
    "deny.toml",
    "docs/legal/heroicons-LICENSE.txt",
    "scripts/env.sh",
    "scripts/env.ps1",
];

/// SHA-256 of the Apache License 2.0 text in `LICENSE`, with LF line endings.
pub const LICENSE_SHA256: &str = "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30";

/// The Git authority paragraph of `AGENTS.md` while no remote exists.
pub const GIT_AUTHORITY: &str = "This repository has no remote yet";

/// Folders where a symbolic link would let a build or a check read outside the tree.
const NO_LINK_FOLDERS: [&str; 5] = ["src/", "xtask/", "examples/", "docs/", "scripts/"];

/// Text files read for absolute machine paths (`.rs` files are not: tests may need them).
const MACHINE_PATH_EXTENSIONS: [&str; 7] = ["md", "toml", "yml", "yaml", "json", "ps1", "sh"];

pub fn check_required(entries: &[Entry]) -> Vec<Violation> {
    REQUIRED_FILES
        .iter()
        .filter(|required| {
            !entries
                .iter()
                .any(|entry| entry.is_file() && entry.path == **required)
        })
        .map(|required| Violation::new(*required, "required file not found"))
        .collect()
}

pub fn check_license(bytes: &[u8]) -> Vec<Violation> {
    let found = sha256_hex(bytes);
    if found == LICENSE_SHA256 {
        return Vec::new();
    }
    vec![Violation::new(
        "LICENSE",
        format!("SHA-256 is {found}; the Apache License 2.0 text has {LICENSE_SHA256}"),
    )]
}

pub fn check_git_authority(agents: &str) -> Vec<Violation> {
    if agents.contains(GIT_AUTHORITY) {
        return Vec::new();
    }
    vec![Violation::new(
        "AGENTS.md",
        format!("the Git authority paragraph must say \"{GIT_AUTHORITY}\""),
    )]
}

pub fn check_links_absent(entries: &[Entry]) -> Vec<Violation> {
    entries
        .iter()
        .filter(|entry| {
            entry.kind == Kind::Link
                && NO_LINK_FOLDERS
                    .iter()
                    .any(|folder| entry.path.starts_with(folder))
        })
        .map(|entry| Violation::new(&entry.path, "symbolic links are not allowed here"))
        .collect()
}

/// Whether `entry` is a text file read for absolute machine paths. Recorded test inputs
/// (`src/**/tests/fixtures/`) are not read.
pub fn reads_machine_paths(entry: &Entry) -> bool {
    entry.is_file()
        && entry
            .extension()
            .is_some_and(|extension| MACHINE_PATH_EXTENSIONS.contains(&extension))
        && !(entry.path.starts_with("src/") && entry.path.contains("/tests/fixtures/"))
}

/// A drive letter followed by `:\Dev\` or `:\Users\` (any case; `\\` and `/` separators
/// too) on any line of `text`.
pub fn check_machine_paths(path: &str, text: &str) -> Vec<Violation> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| has_machine_path(line.as_bytes()))
        .map(|(index, _)| {
            Violation::at(
                path,
                index + 1,
                "absolute machine path; tracked files must not depend on where the repository \
                 or a user folder is",
            )
        })
        .collect()
}

fn has_machine_path(bytes: &[u8]) -> bool {
    (1..bytes.len()).any(|colon| {
        bytes[colon] == b':'
            && bytes[colon - 1].is_ascii_alphabetic()
            && (colon < 2 || !bytes[colon - 2].is_ascii_alphanumeric())
            && machine_folder(&bytes[colon + 1..])
    })
}

/// `rest` starts with a separator, `Dev` or `Users`, and a separator.
fn machine_folder(rest: &[u8]) -> bool {
    let Some(after) = separator(rest) else {
        return false;
    };
    ["dev", "users"].iter().any(|folder| {
        after.len() > folder.len()
            && after[..folder.len()].eq_ignore_ascii_case(folder.as_bytes())
            && separator(&after[folder.len()..]).is_some()
    })
}

/// The bytes after one `\`, `\\` or `/` at the start of `bytes`.
fn separator(bytes: &[u8]) -> Option<&[u8]> {
    match bytes {
        [b'\\', b'\\', rest @ ..] | [b'\\', rest @ ..] | [b'/', rest @ ..] => Some(rest),
        _ => None,
    }
}
