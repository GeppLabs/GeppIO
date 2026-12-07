//! `check repo`: required files, the licence text, the changelog against the workspace
//! version, relative Markdown links, symbolic links, absolute machine paths, the Git
//! authority paragraph and the plugin contract's declaration file against the crate.

mod changelog;
mod files;
mod links;

use std::collections::BTreeSet;

pub use files::reads_machine_paths;
pub use links::reads_links;

use crate::report::Violation;
use crate::tree::Entry;

/// What `check repo` reads. A file that could not be found is `None`.
pub struct Inputs<'a> {
    pub entries: &'a [Entry],
    pub root_manifest: Option<&'a str>,
    pub license: Option<&'a [u8]>,
    pub changelog: Option<&'a str>,
    pub agents: Option<&'a str>,
    /// `(path, text)` of every file [`reads_links`] selects.
    pub markdown: &'a [(String, String)],
    /// `(path, text)` of every file [`reads_machine_paths`] selects.
    pub text_files: &'a [(String, String)],
    /// `(path, text)` of every Rust source file.
    pub rust_sources: &'a [(String, String)],
    /// The name of the account running the check, when the system gives one.
    pub user: Option<&'a str>,
    /// The tracked declaration file for plugin authors, when it exists.
    pub declaration: Option<&'a str>,
    /// What the plugin contract renders for it.
    pub rendered_declaration: &'a str,
}

pub fn check(inputs: &Inputs<'_>) -> Vec<Violation> {
    let mut violations = files::check_required(inputs.entries);
    if let Some(license) = inputs.license {
        violations.extend(files::check_license(license));
    }
    violations.extend(changelog::check(inputs.changelog, inputs.root_manifest));
    let existing: BTreeSet<&str> = inputs
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    for (path, text) in inputs.markdown {
        violations.extend(links::check(path, text, &existing));
    }
    violations.extend(files::check_links_absent(inputs.entries));
    for (path, text) in inputs.text_files {
        violations.extend(files::check_machine_paths(path, text));
    }
    if let Some(user) = inputs.user {
        for (path, text) in inputs.text_files.iter().chain(inputs.rust_sources) {
            violations.extend(files::check_user_name(path, text, user));
        }
    }
    if let Some(agents) = inputs.agents {
        violations.extend(files::check_git_authority(agents));
    }
    violations.extend(files::check_declaration(
        inputs.declaration,
        inputs.rendered_declaration,
    ));
    violations
}

#[cfg(test)]
mod tests;
