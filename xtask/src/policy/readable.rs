//! The source rules read the code [`strip`] leaves of a file. Where the compiler would read the
//! file in another way, a rule could pass over code in silence, so each such form is refused,
//! in every Rust file: a first line that the compiler drops (`#!/*` opens a comment here
//! alone), a leading block between lines of `---`, and any character outside ASCII in the
//! code, since the compiler has its own idea of which are spaces and which belong to a name.
//! Comments and literals may hold any character. For the same reason every crate has one
//! edition: before 2021, `cr"..."` was a name and a string.

use crate::manifest::{self, Manifest};
use crate::metadata::Metadata;
use crate::report::Violation;
use crate::rust_source::strip;

const RULE: &str = "these checks and the compiler would read the file in two ways \
                    (docs/architecture/crates.md)";
/// The edition [`strip`] reads.
const EDITION: &str = "2024";

/// Every target of every crate cargo builds from a path, the libraries included.
pub fn check_editions(metadata: &Metadata) -> Vec<Violation> {
    let mut violations = Vec::new();
    for package in metadata.path_packages() {
        for target in &package.targets {
            if target.edition != EDITION {
                violations.push(Violation::new(
                    &package.manifest,
                    format!(
                        "`{}` is compiled as edition {}: every crate is of edition {EDITION}; \
                         {RULE}",
                        target.src_path, target.edition
                    ),
                ));
            }
        }
    }
    violations
}

/// The edition a manifest of the plugin engine's module names, since that workspace is not in
/// this one's metadata: the root's own, and each member's from the root.
pub fn check_manifest_edition(path: &str, text: &str) -> Vec<Violation> {
    let manifest = Manifest::parse(text);
    let mut named = false;
    let mut violations = Vec::new();
    for table in &manifest.tables {
        for entry in &table.entries {
            let right = match (table.name.as_str(), entry.key.as_str()) {
                ("workspace.package", "edition") => {
                    manifest::string(&entry.value).as_deref() == Some(EDITION)
                }
                ("package", "edition.workspace") => entry.value == "true",
                (_, key) if key.split('.').next() == Some("edition") => false,
                _ => continue,
            };
            named |= right;
            if !right {
                violations.push(Violation::at(path, entry.line, edition_rule()));
            }
        }
    }
    if !named && violations.is_empty() {
        violations.push(Violation::new(path, edition_rule()));
    }
    violations
}

fn edition_rule() -> String {
    format!(
        "the module's edition is {EDITION}, named once in the root's `[workspace.package]` and \
         taken by each member with `edition.workspace = true`; {RULE}"
    )
}

pub fn check_readable(path: &str, source: &str) -> Vec<Violation> {
    let mut violations = Vec::new();
    let dropped = source.starts_with("#!") && !source.starts_with("#![");
    if dropped || source.trim_start().starts_with("---") {
        violations.push(Violation::at(
            path,
            1,
            format!(
                "starts with a line that is not Rust: remove it (an attribute starts with `#![`, \
                 without a space); {RULE}"
            ),
        ));
    }
    for (index, line) in strip(source).lines().enumerate() {
        if let Some(character) = line.chars().find(|character| !character.is_ascii()) {
            violations.push(Violation::at(
                path,
                index + 1,
                format!("`{character}` in the code: write it in ASCII; {RULE}"),
            ));
        }
    }
    violations
}
