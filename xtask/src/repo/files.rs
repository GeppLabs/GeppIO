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
    crate::release_size::RECORD,
];

/// SHA-256 of the Apache License 2.0 text in `LICENSE`, with LF line endings.
pub const LICENSE_SHA256: &str = "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30";

/// The Git authority paragraph of `AGENTS.md` names the one repository changes are pushed to.
pub const GIT_AUTHORITY: &str = "verified `origin/main` of `GeppLabs/GeppIO` (ID `1492863615`)";

/// The same paragraph names the component libraries' repository, which GeppIO builds from
/// `../GeppUI`, as the one other repository changes are pushed to.
pub const GEPPUI_AUTHORITY: &str = "`main` of `GeppLabs/GeppUI` (ID `1492988794`)";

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
    [GIT_AUTHORITY, GEPPUI_AUTHORITY]
        .into_iter()
        .filter(|required| !agents.contains(required))
        .map(|required| {
            Violation::new(
                "AGENTS.md",
                format!("the Git authority paragraph must say \"{required}\""),
            )
        })
        .collect()
}

/// The declaration file for plugin authors, as the repository tracks it.
pub const DECLARATION: &str = geppio_plugin_api::dts::PATH;

/// The tracked declaration file is what the plugin contract renders (its first line names the
/// API level): a change to the contract's tables changes it, and `bless` writes it.
pub fn check_declaration(tracked: Option<&str>, rendered: &str) -> Vec<Violation> {
    match tracked {
        None => vec![Violation::new(DECLARATION, "required file not found")],
        Some(text) if text == rendered => Vec::new(),
        Some(text) => {
            let line = text
                .lines()
                .zip(rendered.lines())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| text.lines().count().min(rendered.lines().count()))
                + 1;
            vec![Violation::at(
                DECLARATION,
                line,
                "not what the plugin contract renders (geppio_plugin_api::dts::render); run \
                 `cargo run --locked -p xtask -- bless`",
            )]
        }
    }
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

/// Whether `entry` is a text file read for absolute machine paths. Recorded test cases and
/// results (`src/**/tests/cases/`, `src/**/tests/golden/`) hold Windows paths as data and are
/// not read.
pub fn reads_machine_paths(entry: &Entry) -> bool {
    entry.is_file()
        && entry
            .extension()
            .is_some_and(|extension| MACHINE_PATH_EXTENSIONS.contains(&extension))
        && !(entry.path.starts_with("src/")
            && RECORDED_FOLDERS
                .iter()
                .any(|folder| entry.path.contains(folder)))
}

/// The folders of recorded test cases and results.
const RECORDED_FOLDERS: [&str; 2] = ["/tests/cases/", "/tests/golden/"];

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

/// Account names too short or too generic to look for.
const IGNORED_USERS: [&str; 6] = [
    "user",
    "admin",
    "administrator",
    "runner",
    "runneradmin",
    "root",
];

/// The name of the account running the check must not appear in a tracked file: a path or a
/// name copied from the machine is personal data. Compared without regard to ASCII case, as
/// a whole word. Names of fewer than four characters and generic ones are not looked for.
pub fn check_user_name(path: &str, text: &str, user: &str) -> Vec<Violation> {
    let user = user.to_ascii_lowercase();
    if user.len() < 4 || IGNORED_USERS.contains(&user.as_str()) {
        return Vec::new();
    }
    text.lines()
        .enumerate()
        .filter(|(_, line)| has_word(&line.to_ascii_lowercase(), &user))
        .map(|(index, _)| {
            Violation::at(
                path,
                index + 1,
                "contains the name of the account running the check; use a neutral name",
            )
        })
        .collect()
}

fn has_word(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(start, _)| {
        let before = line[..start].chars().next_back();
        let after = line[start + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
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
